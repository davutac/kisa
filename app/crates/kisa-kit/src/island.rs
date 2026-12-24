//! Elements that move inside a window that does not.
//!
//! `window_root` lands every change at once, which reaches the whole tree. An
//! element that animates has to opt out of that, and its contents have to opt
//! back in, or they would fade and spring on Rune's defaults. The two calls
//! cannot share one element: `instant_changes` wins over `animated_changes`.

use crate::look::Look;
use crate::motion::Mode;
use rune::{Anim, El, Transition};

/// What stands inside something that moves: it changes at once, and comes with
/// its shell instead of on its own. Without `mount_whole` the first element
/// under an animated shell still plays Rune's default fade, which shows as soon
/// as the shell itself appears without motion.
pub fn still(content: El) -> El {
    content.instant_changes().mount_whole()
}

/// `shell` animates, `content` does not. Put the shell's own motion
/// (`transition`, `opacity_motion`, `offset_motion`, …) on it before the call.
pub fn island(shell: El, content: El) -> El {
    shell.animated_changes().child(still(content))
}

/// `shell` enters and leaves with `transition` on `anim`, both ways.
pub fn presence(shell: El, transition: Transition, anim: Anim, content: El) -> El {
    island(
        shell.transition(transition).transition_motion(anim, anim),
        content,
    )
}

/// Fades in and out. The common case of [`presence`].
pub fn fade(shell: El, anim: Anim, content: El) -> El {
    presence(shell, Transition::opacity(), anim, content)
}

/// Always mounted, drawn while `shown`: icons that appear on hover from state,
/// tints behind a row, the splitter's line. Hidden, it takes no input.
pub fn shown(el: El, shown: bool, anim: Anim) -> El {
    let el = el
        .animated_changes()
        .opacity(if shown { 1.0 } else { 0.0 })
        .opacity_motion(anim);
    if shown { el } else { el.inert() }
}

/// Enters with `insertion` and leaves at once: CSS `starting:` without a
/// matching `ending:`. Combine an offset with `Transition::opacity()`; alone
/// it arrives fully opaque.
pub fn entrance(shell: El, insertion: Transition, anim: Anim, content: El) -> El {
    island(
        shell
            .transition(Transition::asymmetric(insertion, Transition::none()))
            .transition_motion(anim, Anim::INSTANT),
        content,
    )
}

/// An [`entrance`] that travels to its place from `from` and fades in, or only fades in when the
/// system asks for reduced motion.
pub fn ease_in(look: Look, shell: El, from: (f32, f32), secs: f32, content: El) -> El {
    let fade = Transition::opacity();
    let insertion = if look.motion.mode == Mode::Full {
        Transition::offset(from.0, from.1).combined(fade)
    } else {
        fade
    };
    entrance(shell, insertion, look.motion.css_transition(secs), content)
}
