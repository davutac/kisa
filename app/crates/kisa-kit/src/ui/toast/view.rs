//! Where the toasts sit, how they move, and how they are swiped away.

use super::{Swipe, Toast, ToastId, ToastKind, Toasts, VISIBLE};
use crate::font;
use crate::icons::lucide::{CIRCLE_CHECK, INFO, OCTAGON_X, TRIANGLE_ALERT};
use crate::island::still;
use crate::look::Look;
use crate::motion::{TW_OUT, secs};
use crate::paint::{radius, shadow, shadows};
use crate::spinner::spinner;
use crate::ui::Lens;
use crate::ui::button::{Button, Size};
use rune::{Anim, Drag, Edge, El, Key, KeyEvent, Phase, Transition, Tx, col, el, icon, row, text};
use std::rc::Rc;

/// Key of the element around all toasts.
pub(super) const REGION: &str = "toasts";
const WIDTH: f32 = 356.0;
/// Between the stack and the window's edges.
const INSET: f32 = 24.0;
/// How far an older toast peeks out, and what parts them when they are apart.
const STEP: f32 = 14.0;
const SHRINK: f32 = 0.05;
const RADIUS: f32 = radius::LG;

/// A swipe picks its direction after this many points.
const SLOP: f32 = 8.0;
const FAR_ENOUGH: f32 = 40.0;
/// Points per second.
const FLICK: f32 = 300.0;

pub(super) fn toast_key(id: ToastId) -> String {
    format!("toast-{}", id.0)
}

impl<S: 'static> Toasts<S> {
    /// Puts the stack into `layer`; call it last, so that it lies over
    /// dialogs too.
    pub fn build(
        &self,
        look: Look,
        lens: impl Fn(&mut S) -> &mut Self + 'static,
        layer: &mut Vec<El>,
    ) {
        let lens = Self::lens_of(lens);
        let expanded = self.expanded();
        let front = self.entries.last().and_then(|entry| entry.height);
        let heights: f32 = self.entries.iter().filter_map(|entry| entry.height).sum();
        #[expect(clippy::cast_precision_loss, reason = "a handful of toasts")]
        let gaps = self.entries.len().saturating_sub(1) as f32 * STEP;
        let height = if expanded {
            heights + gaps
        } else {
            front.unwrap_or(0.0)
        };

        let mut region = el()
            .pin(None, None, Some(INSET), Some(INSET))
            .w(WIDTH.min(look.window.0 - 2.0 * INSET))
            // A leaving toast keeps its place from the region's top, so the
            // region must not change its height: it is a line at the bottom,
            // and `reach` is what the pointer can be over.
            .h(0.0)
            // Leaving toasts fade here, so the region outlives the last one.
            .animated_changes()
            .transition(Transition::none());
        let mut below = 0.0;
        let mut toasts = Vec::with_capacity(self.entries.len());
        for (index, entry) in self.entries.iter().rev().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "a handful of toasts")]
            let place = index as f32;
            let (lift, scale, tall) = if expanded {
                (below + place * STEP, 1.0, entry.height)
            } else {
                (place * STEP, 1.0 - place * SHRINK, front)
            };
            below += entry.height.unwrap_or(0.0);
            if index < VISIBLE {
                toasts.push(self.shell(look, &lens, entry, index, lift, scale, tall));
            }
        }
        let reach = el()
            .key("reach")
            .pin(Some(0.0), None, Some(0.0), Some(0.0))
            .h(height)
            .a11y_hidden();
        region = region
            .child(if self.entries.is_empty() {
                reach
            } else {
                reach.hit()
            })
            .children(toasts.into_iter().rev());
        if self.entries.is_empty() {
            region = region.inert();
        } else {
            let hover = Rc::clone(&lens);
            let focus = Rc::clone(&lens);
            region = region
                .on_hover_change(move |s: &mut S, inside, tx: &mut Tx| {
                    let toasts = hover(s);
                    toasts.hovered = inside;
                    toasts.settle(tx);
                })
                .on_focus_within_change(move |s: &mut S, inside, tx: &mut Tx| {
                    let toasts = focus(s);
                    toasts.focused = inside;
                    toasts.settle(tx);
                });
        }
        layer.push(region.key(REGION).role("region").label("Notifications"));
    }

    #[expect(clippy::too_many_arguments, reason = "one toast's place in the stack")]
    fn shell(
        &self,
        look: Look,
        lens: &Lens<S, Self>,
        entry: &super::Entry<S>,
        index: usize,
        lift: f32,
        scale: f32,
        tall: Option<f32>,
    ) -> El {
        let theme = look.theme;
        let id = entry.id;
        let fade = look.motion.css_ease(secs::TOAST, TW_OUT);
        // `motion-reduce:transition-opacity`: with less motion it only fades.
        let travel = look.motion.css_safe(secs::TOAST, TW_OUT);
        let swipe = self.swipe.as_ref().filter(|swipe| swipe.id == id);
        let [x, y] = swipe.map_or([0.0, 0.0], |swipe| swipe.offset);
        let travel = if swipe.is_some() {
            Anim::INSTANT
        } else {
            travel
        };

        let enters = if index > 0 {
            Transition::opacity()
        } else if look.motion.full() {
            Transition::move_edge(Edge::Bottom)
        } else {
            Transition::none()
        };
        let measured = Rc::clone(lens);
        let mut inside = content(look, lens, entry).on_layout_tx(
            move |s: &mut S, rect: [f32; 4], _: &mut Tx| {
                let toasts = measured(s);
                if let Some(entry) = toasts.entries.iter_mut().find(|entry| entry.id == id) {
                    entry.height = Some(rect[3]);
                }
            },
        );
        if tall.is_none() {
            inside = inside.w_full();
        }
        let mut face = shadows(
            col()
                .w_full()
                .items_stretch()
                .justify_center()
                .radius(RADIUS)
                .fill(theme.popover),
            shadow::LG,
        );
        if let Some(countdown) = &entry.countdown {
            face = face.child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .clip_rounded(RADIUS)
                    .child(countdown.bar(look)),
            );
        }
        face = face.child(inside).child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(RADIUS)
                .border(1.0, theme.border)
                .inert(),
        );
        if let Some(tall) = tall {
            face = face.h(tall);
        }

        let escape = Rc::clone(lens);
        let drag = Rc::clone(lens);
        let mut shell = el()
            .key(toast_key(id))
            .pin(Some(0.0), None, Some(0.0), Some(0.0))
            .animated_changes()
            .offset(x, y - lift)
            .offset_motion(travel)
            .scale(scale)
            .scale_motion(travel)
            .transition(Transition::asymmetric(enters, Transition::opacity()))
            .transition_motion(if index > 0 { fade } else { travel }, fade)
            .radius(RADIUS)
            .focusable(true)
            // A press leaves the focus where the user is working.
            .keyboard_focus_only()
            .preserve_focus_on_press(true)
            .focus_ring(2.0, 0.0, theme.ring)
            .role(if entry.toast.kind == ToastKind::Error {
                "alert"
            } else {
                "status"
            })
            .label(spoken(&entry.toast))
            .on_key(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                // Only this toast goes; whatever else listens to Escape stays.
                if event.key != Key::Escape {
                    return false;
                }
                let lens = Rc::clone(&escape);
                Self::dismiss(s, move |s| lens(s), id, tx);
                true
            })
            .on_drag(move |s: &mut S, event: &mut Drag, tx: &mut Tx| {
                swiped(s, &drag, id, event, tx);
            });
        if let Some(tall) = tall {
            shell = shell.animated_height(tall, travel);
        }
        shell.child(still(face))
    }
}

/// What a screen reader says for the whole toast.
fn spoken<S>(toast: &Toast<S>) -> String {
    match &toast.description {
        Some(description) => format!("{}. {description}", toast.title),
        None => toast.title.clone(),
    }
}

fn content<S: 'static>(look: Look, lens: &Lens<S, Toasts<S>>, entry: &super::Entry<S>) -> El {
    let theme = look.theme;
    let toast = &entry.toast;
    let counting = entry.countdown.is_some();
    // 16 of padding inside a border of 1.
    let mut inside = row().w_full().items_center().gap(8.0).padding(17.0);

    if let Some(countdown) = &entry.countdown {
        inside = inside.child(countdown.number(look));
    } else if let Some(art) = art(look, toast.kind) {
        inside = inside.child(art);
    }

    let title = if counting {
        text(toast.title.to_uppercase())
            .font(font::wider(font::semibold(font::sized(
                10.5,
                font::leading::NORMAL,
            ))))
            .color(theme.muted_foreground)
            .truncate()
    } else {
        text(toast.title.clone())
            .font(font::medium(font::sized(13.0, font::leading::NORMAL)))
            .color(theme.popover_foreground)
            .wrap()
    };
    let mut words = col()
        .items_stretch()
        .grow(1.0)
        .shrink()
        .flex_basis(0.0)
        .min_w(0.0)
        .gap(2.0)
        .a11y_hidden()
        .child(title);
    if let Some(description) = &toast.description {
        let style = font::sized(13.0, font::leading::NORMAL);
        let line = text(description.clone());
        words = words.child(if counting {
            line.font(font::medium(style))
                .color(theme.popover_foreground)
                .truncate()
        } else {
            line.font(style).color(theme.muted_foreground).max_lines(3)
        });
    }
    inside = inside.child(words);

    if let Some((label, run)) = &toast.action {
        let id = entry.id;
        let lens = Rc::clone(lens);
        let run = Rc::clone(run);
        inside = inside.child(
            Button::new(format!("{}-action", toast_key(id)))
                .label(label.clone())
                .size(Size::Sm)
                .on_press(move |s: &mut S, tx: &mut Tx| {
                    run(s, tx);
                    let lens = Rc::clone(&lens);
                    Toasts::dismiss(s, move |s| lens(s), id, tx);
                })
                .build(look)
                .keyboard_focus_only()
                .preserve_focus_on_press(true),
        );
    }
    inside
}

fn art(look: Look, kind: ToastKind) -> Option<El> {
    let color = look.theme.popover_foreground;
    let art = match kind {
        ToastKind::Default => return None,
        ToastKind::Success => &CIRCLE_CHECK,
        ToastKind::Error => &OCTAGON_X,
        ToastKind::Info => &INFO,
        ToastKind::Warning => &TRIANGLE_ALERT,
        ToastKind::Loading => return Some(spinner(look, 16.0).color(color).a11y_hidden()),
    };
    Some(icon(art, 16.0).color(color).a11y_hidden())
}

/// Down and to the right it follows the pointer; any other way it holds back.
fn swiped<S: 'static>(
    s: &mut S,
    lens: &Lens<S, Toasts<S>>,
    id: ToastId,
    event: &Drag,
    tx: &mut Tx,
) {
    let toasts = lens(s);
    match event.phase {
        Phase::Down => {}
        Phase::Move => {
            let along_x = match &toasts.swipe {
                Some(swipe) => swipe.along_x,
                None if event.dx.hypot(event.dy) < SLOP => return tx.live_only(),
                None => event.dx.abs() > event.dy.abs(),
            };
            let offset = if along_x {
                [resist(event.dx), 0.0]
            } else {
                [0.0, resist(event.dy)]
            };
            toasts.swipe = Some(Swipe {
                id,
                along_x,
                offset,
            });
            toasts.settle(tx);
        }
        Phase::Up => {
            let Some(swipe) = toasts.swipe.take() else {
                return;
            };
            toasts.settle(tx);
            let (way, speed) = if swipe.along_x {
                (event.dx, event.velocity[0])
            } else {
                (event.dy, event.velocity[1])
            };
            if !event.escaped && (way >= FAR_ENOUGH || way > SLOP && speed >= FLICK) {
                let lens = Rc::clone(lens);
                Toasts::dismiss(s, move |s| lens(s), id, tx);
            }
        }
    }
}

fn resist(distance: f32) -> f32 {
    if distance > 0.0 {
        distance
    } else {
        distance.signum() * 4.0 * (distance.abs() / 4.0).ln_1p()
    }
}
