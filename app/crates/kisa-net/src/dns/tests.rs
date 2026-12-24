#![allow(clippy::unwrap_used)]

use hickory_resolver::config::{ConnectionConfig, NameServerConfig};
use tokio::net::UdpSocket;

use super::*;

/// Answers every question with `code` and these TXT records, each a list of parts.
async fn name_server(code: u8, records: &'static [&'static [&'static str]]) -> TxtResolver {
    let socket = UdpSocket::bind(("127.0.0.1", 0)).await.unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut query = [0; 512];
        while let Ok((_, client)) = socket.recv_from(&mut query).await {
            // The question is the name, up to its empty label, then a type and a class.
            let name = query[12..].iter().position(|byte| *byte == 0).unwrap();
            let question = &query[12..12 + name + 5];
            let mut reply = query[..2].to_vec();
            reply.extend([0x81, 0x80 | code, 0, 1, 0, records.len() as u8, 0, 0, 0, 0]);
            reply.extend(question);
            for parts in records {
                let data: Vec<u8> = parts
                    .iter()
                    .flat_map(|part| [&[part.len() as u8], part.as_bytes()].concat())
                    .collect();
                // The name by reference to the question, TXT, IN, a minute.
                reply.extend([0xc0, 0x0c, 0, 16, 0, 1, 0, 0, 0, 60, 0, data.len() as u8]);
                reply.extend(data);
            }
            socket.send_to(&reply, client).await.unwrap();
        }
    });

    let mut connection = ConnectionConfig::udp();
    connection.port = address.port();
    let server = NameServerConfig::new(address.ip(), true, vec![connection]);
    TxtResolver {
        config: Some(ResolverConfig::from_name_servers(vec![server])),
    }
}

#[tokio::test]
async fn joins_the_parts_of_each_record() {
    let resolver = name_server(
        0,
        &[&["v=BIMI1; l=https://example.com/", "logo.svg"], &["other"]],
    )
    .await;
    let mut records = resolver.lookup("default._bimi.example.com").await.unwrap();
    records.sort();
    assert_eq!(
        records,
        ["other", "v=BIMI1; l=https://example.com/logo.svg"]
    );
}

/// The difference decides whether "no logo" is remembered.
#[tokio::test]
async fn tells_a_name_without_records_from_a_failing_name_server() {
    const NAME: &str = "default._bimi.example.com";
    assert_eq!(name_server(0, &[]).await.lookup(NAME).await, Ok(vec![]));
    assert_eq!(name_server(3, &[]).await.lookup(NAME).await, Ok(vec![]));
    assert_eq!(
        name_server(2, &[]).await.lookup(NAME).await,
        Err(DnsError::Unavailable)
    );
}

#[tokio::test]
async fn refuses_a_name_that_cannot_exist() {
    let name = format!("{}.example.com", "a".repeat(64));
    assert_eq!(
        TxtResolver::system().lookup(&name).await,
        Err(DnsError::InvalidName)
    );
}
