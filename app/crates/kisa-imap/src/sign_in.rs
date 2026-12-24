//! Signing in: `LOGIN`, or `AUTHENTICATE` with a password or an access token.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use kisa_mail::session::ImapAuth;
use secrecy::{ExposeSecret as _, SecretString};
use zeroize::Zeroizing;

use crate::command::Command;
use crate::connection::Connection;
use crate::failure::Failure;

type Answer = Option<Zeroizing<Vec<u8>>>;

/// Signs the account in. Only the server's own refusal is one: a server that is too busy, or a
/// connection that breaks, says nothing about the credentials.
pub(crate) async fn sign_in(
    connection: &mut Connection,
    auth: &ImapAuth,
    server: (&str, u16),
) -> Result<(), Failure> {
    let signed_in = match auth {
        ImapAuth::OAuth {
            user, access_token, ..
        } => with_token(connection, user, access_token, server).await,
        ImapAuth::Password { user, password } => with_password(connection, user, password).await,
    };

    signed_in.map_err(|failure| match failure {
        Failure::Refused(_) => Failure::SignIn,
        other => other,
    })
}

async fn with_password(
    connection: &mut Connection,
    user: &str,
    password: &SecretString,
) -> Result<(), Failure> {
    // Exchange takes `DOMAIN\user/mailbox` with LOGIN and mistakes it with the others.
    let is_plain_name = !user.contains(['\\', '/']);

    if is_plain_name && connection.has("AUTH=PLAIN") {
        return with_plain(connection, user, password).await;
    }
    if is_plain_name && connection.has("AUTH=LOGIN") {
        return with_login_dialog(connection, user, password).await;
    }
    if connection.has("LOGINDISABLED") {
        return Err(Failure::SignIn);
    }

    let command = Command::new("LOGIN")
        .string(user)
        .and_then(|command| command.string(password.expose_secret()))
        .map_err(|_| Failure::SignIn)?;
    connection.run(command).await
}

async fn with_plain(
    connection: &mut Connection,
    user: &str,
    password: &SecretString,
) -> Result<(), Failure> {
    let password = password.expose_secret();

    if user.contains('\0') || password.contains('\0') {
        return Err(Failure::SignIn);
    }

    let mut answer = Some(encode(&["", "\0", user, "\0", password]));

    connection
        .run_dialog(
            Command::new("AUTHENTICATE").word("PLAIN"),
            // One challenge is all there is; anything after it is called off.
            &mut |_| answer.take().or_else(cancel),
        )
        .await
}

/// The dialog of `AUTH=LOGIN`, whose questions are words in base64.
async fn with_login_dialog(
    connection: &mut Connection,
    user: &str,
    password: &SecretString,
) -> Result<(), Failure> {
    let mut is_user_sent = false;

    let mut answer = |challenge: &[u8]| -> Answer {
        let question = BASE64.decode(challenge).unwrap_or_default();
        let question = String::from_utf8_lossy(&question).to_lowercase();
        let question = question.trim_end_matches([':', '\0']);

        match question {
            "username" | "user name" => {}
            "" if !is_user_sent => {}
            "password" => return Some(encode(&[password.expose_secret()])),
            _ => return cancel(),
        }

        is_user_sent = true;
        Some(encode(&[user]))
    };

    connection
        .run_dialog(Command::new("AUTHENTICATE").word("LOGIN"), &mut answer)
        .await
}

/// `OAUTHBEARER` (RFC 7628), or Google's and Microsoft's older `XOAUTH2`.
async fn with_token(
    connection: &mut Connection,
    user: &str,
    token: &SecretString,
    (host, port): (&str, u16),
) -> Result<(), Failure> {
    let token = token.expose_secret();

    // Fields are told apart by a control character, so none may be inside one.
    if user
        .chars()
        .chain(token.chars())
        .any(|c| c.is_ascii_control())
    {
        return Err(Failure::SignIn);
    }

    let (mechanism, payload, acknowledgement) = if connection.has("AUTH=OAUTHBEARER") {
        let name = user.replace('=', "=3D").replace(',', "=2C");
        let port = port.to_string();
        let payload = [
            "n,a=",
            &name,
            ",\x01host=",
            host,
            "\x01port=",
            &port,
            "\x01auth=Bearer ",
            token,
            "\x01\x01",
        ];
        ("OAUTHBEARER", encode(&payload), "AQ==")
    } else if connection.has("AUTH=XOAUTH2") || connection.has("AUTH=XOAUTH") {
        let payload = ["user=", user, "\x01auth=Bearer ", token, "\x01\x01"];
        ("XOAUTH2", encode(&payload), "")
    } else {
        // The server takes no tokens at all, which says nothing about this one.
        return Err(Failure::Unreadable);
    };

    let command = Command::new("AUTHENTICATE").word(mechanism);
    let (command, mut payload) = if connection.has("SASL-IR") {
        (command.secret(&payload), None)
    } else {
        (command, Some(payload))
    };

    connection
        .run_dialog(command, &mut |_| {
            // With the token sent, a challenge explains why it was refused. The server waits for
            // an acknowledgement before it says so in its reply.
            payload
                .take()
                .or_else(|| Some(Zeroizing::new(acknowledgement.as_bytes().to_vec())))
        })
        .await
}

fn encode(pieces: &[&str]) -> Zeroizing<Vec<u8>> {
    let length = pieces.iter().map(|piece| piece.len()).sum();
    let mut plain = Zeroizing::new(Vec::with_capacity(length));

    for piece in pieces {
        plain.extend_from_slice(piece.as_bytes());
    }

    let mut encoded = Zeroizing::new(vec![0; length.div_ceil(3) * 4]);
    let written = BASE64
        .encode_slice(plain.as_slice(), encoded.as_mut_slice())
        .unwrap_or_default();
    encoded.truncate(written);
    encoded
}

/// `*` calls an exchange off (RFC 3501, section 6.2.2).
fn cancel() -> Answer {
    Some(Zeroizing::new(b"*".to_vec()))
}
