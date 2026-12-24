//! The words, and how they are put on a pipe.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

/// The least a picture's height is divided into, in pixels. A change to a message sends only the
/// strips it touches.
pub const STRIP: u32 = 512;
/// Past any word of ours. It keeps a broken pipe from asking for the machine's memory.
const LONGEST: u32 = 256 * 1024 * 1024;

/// Which message is meant. Kisa counts them and uses no number twice.
pub type View = u64;

/// From Kisa.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub enum Order {
    /// Before anything else. The rule lists are WebKit content rules: what a message may load while
    /// images are blocked, and once they are allowed.
    Rules {
        directory: String,
        blocked: String,
        images: String,
    },
    Open {
        view: View,
        size: Size,
    },
    /// Shows a document in place of the one before. `script` is Kisa's own, for a world the page
    /// cannot see.
    Load {
        view: View,
        load: u64,
        html: String,
        script: String,
        images: bool,
    },
    Size {
        view: View,
        size: Size,
    },
    /// Which part of the message is to be drawn: from here down, in pixels.
    Show {
        view: View,
        top: u32,
    },
    /// The last picture has arrived, so another may be sent.
    Next {
        view: View,
    },
    /// Runs a script of Kisa's in its own world and answers with [`Report::Result`].
    Run {
        view: View,
        call: u64,
        script: String,
    },
    Pointer {
        view: View,
        pointer: Pointer,
    },
    /// Whether the message has the keyboard, which changes how selected text looks.
    Focus {
        view: View,
        focused: bool,
    },
    Close {
        view: View,
    },
}

/// Everything is in the screen's own pixels. `scale` is how many of them make a pixel of the page.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Size {
    pub width: u32,
    /// Of the part that is drawn, not of the message.
    pub height: u32,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pointer {
    pub action: Action,
    /// In pixels from the message's top left corner.
    pub x: f64,
    pub y: f64,
    /// 1 is the first button and 2 the wheel.
    pub button: u32,
    /// Two for a double click.
    pub clicks: u32,
    pub shift: bool,
    /// The first button is held during a move.
    pub held: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Move,
    Press,
    Release,
    Leave,
}

/// What stands between the reader's files and a page that broke out of WebKit.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Barrier {
    /// WebKit's own, for each page by itself.
    Sandbox,
    /// The kernel's, round the whole program.
    Fence,
}

/// From the message view.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub enum Report {
    /// The program runs and can draw.
    Ready { kept_in: Option<Barrier> },
    /// The rules that keep messages off the network could not be installed, so nothing will load.
    RulesFailed,
    /// The document of this load is the one shown from here on.
    Shown { view: View, load: u64 },
    /// What the setup script said, as JSON.
    Said { view: View, message: String },
    /// What a script returned, as JSON. `None` if it failed.
    Result {
        view: View,
        call: u64,
        value: Option<String>,
    },
    /// A link was pressed that the setup script did not see.
    Pressed { view: View, url: String },
    /// WebKit's process for this message stopped.
    Stopped { view: View },
    /// The strips of one drawing are all sent.
    Drawn { view: View },
}

/// A piece of a message as pixels: red, green, blue and opacity, not multiplied, from the top.
#[derive(Debug, PartialEq)]
pub struct Strip {
    pub view: View,
    /// Counted from the message's top, [`STRIP`] pixels each.
    pub index: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Answer {
    Report(Report),
    Strip(Strip),
}

const REPORT: u8 = 1;
const PIXELS: u8 = 2;

pub fn write_order(to: &mut impl Write, order: &Order) -> io::Result<()> {
    write_block(to, &serde_json::to_vec(order)?)?;
    to.flush()
}

/// `None` once the other side has closed the pipe.
pub fn read_order(from: &mut impl Read) -> io::Result<Option<Order>> {
    match read_block(from)? {
        Some(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        None => Ok(None),
    }
}

pub fn write_report(to: &mut impl Write, report: &Report) -> io::Result<()> {
    to.write_all(&[REPORT])?;
    write_block(to, &serde_json::to_vec(report)?)?;
    to.flush()
}

pub fn write_strip(to: &mut impl Write, strip: &Strip) -> io::Result<()> {
    to.write_all(&[PIXELS])?;
    to.write_all(&strip.view.to_le_bytes())?;

    for number in [strip.index, strip.width, strip.height] {
        to.write_all(&number.to_le_bytes())?;
    }

    write_block(to, &strip.pixels)
}

pub fn read_answer(from: &mut impl Read) -> io::Result<Option<Answer>> {
    let mut kind = [0];

    if from.read(&mut kind)? == 0 {
        return Ok(None);
    }

    match kind[0] {
        REPORT => {
            let bytes = read_block(from)?.ok_or(io::ErrorKind::UnexpectedEof)?;
            Ok(Some(Answer::Report(serde_json::from_slice(&bytes)?)))
        }
        PIXELS => {
            let mut view = [0; 8];
            from.read_exact(&mut view)?;
            let [index, width, height] = [read_u32(from)?, read_u32(from)?, read_u32(from)?];
            let pixels = read_block(from)?.ok_or(io::ErrorKind::UnexpectedEof)?;
            let expected = u64::from(width) * u64::from(height) * 4;

            if pixels.len() as u64 != expected {
                return Err(io::ErrorKind::InvalidData.into());
            }

            Ok(Some(Answer::Strip(Strip {
                view: View::from_le_bytes(view),
                index,
                width,
                height,
                pixels,
            })))
        }
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn write_block(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let length = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?;

    if length > LONGEST {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    to.write_all(&length.to_le_bytes())?;
    to.write_all(bytes)
}

fn read_block(from: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0; 4];

    if from.read(&mut length[..1])? == 0 {
        return Ok(None);
    }

    from.read_exact(&mut length[1..])?;
    let length = u32::from_le_bytes(length);

    if length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }

    let mut bytes = vec![0; length as usize];
    from.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

fn read_u32(from: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    from.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}
