//! Recording the browser as a GIF.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, imageops};
use patchwork_domain::chats::{CardKind, ToolCard};
use serde_json::{Value, json};

use super::{Cx, open, required, row, text, with_session};
use crate::core::Error;

/// The widest a GIF's frames are.
const MOST_WIDTH: u32 = 900;

/// The most frames a GIF keeps, the last ones.
const MOST_FRAMES: usize = 120;

pub(super) fn push_frame(frames: &mut VecDeque<Vec<u8>>, png: Vec<u8>) {
    if frames.len() == MOST_FRAMES {
        frames.pop_front();
    }
    frames.push_back(png);
}

pub(super) fn call(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    with_session(cx, |s| {
        let tab = s.current()?;
        match required(args, "action")? {
            "start" => {
                tab.recording = Some(VecDeque::new());
                tab.frame();
                Ok("Recording. Each navigation, click and input adds a frame; call stop to save the GIF.".into())
            }
            "frame" => {
                if tab.recording.is_none() {
                    return Err("Nothing is recording; start first".into());
                }
                tab.frame();
                Ok("Added a frame.".into())
            }
            _ => {
                tab.frame();
                let frames = tab
                    .recording
                    .take()
                    .ok_or("Nothing is recording; start first")?;
                let name = match text(args, "name") {
                    "" => format!("recording-{}", crate::core::system::now_ms()),
                    n => n.trim_end_matches(".gif").to_string(),
                };
                let path = cx.out_dir("recordings")?.join(format!("{name}.gif"));
                let delay = u32::try_from(super::number(args, "frame_ms", 700).clamp(100, 5000))
                    .unwrap_or(700);
                let count = encode(frames, &path, delay)?;
                Ok(ToolCard::new(CardKind::Image, format!("{name}.gif"))
                    .image(path.to_string_lossy())
                    .row(row(format!("{count} frames"), path.to_string_lossy()))
                    .action(open("Open", &path))
                    .action(patchwork_domain::chats::CardAction::SaveAs {
                        label: "Save as".into(),
                        path: path.to_string_lossy().into_owned(),
                    })
                    .data(json!({"path": path}))
                    .to_json())
            }
        }
    })
}

/// Writes `frames` (PNG) as a looping GIF at `path`, each shown `delay_ms`, and returns how
/// many it kept.
pub(super) fn encode(
    frames: VecDeque<Vec<u8>>,
    path: &std::path::Path,
    delay_ms: u32,
) -> Result<usize, Error> {
    if frames.is_empty() {
        return Err("The recording has no frames".into());
    }
    let file = std::fs::File::create(path).map_err(|e| format!("Could not save the GIF: {e}"))?;
    let mut encoder = GifEncoder::new_with_speed(std::io::BufWriter::new(file), 20);
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|e| format!("Could not write the GIF: {e}"))?;
    let count = frames.len();
    for png in frames {
        let picture = image::load_from_memory(&png)
            .map_err(|e| format!("A frame was unreadable: {e}"))?
            .into_rgba8();
        let picture = if picture.width() > MOST_WIDTH {
            let height = picture.height() * MOST_WIDTH / picture.width();
            imageops::resize(&picture, MOST_WIDTH, height, imageops::FilterType::Triangle)
        } else {
            picture
        };
        encoder
            .encode_frame(Frame::from_parts(
                picture,
                0,
                0,
                Delay::from_numer_denom_ms(delay_ms, 1),
            ))
            .map_err(|e| format!("Could not write a frame: {e}"))?;
    }
    Ok(count)
}

#[test]
fn recording_retains_only_exported_frames_in_order() {
    let mut frames = VecDeque::new();
    for i in 0..=MOST_FRAMES * 3 {
        push_frame(&mut frames, i.to_le_bytes().to_vec());
        assert!(frames.len() <= MOST_FRAMES);
    }
    assert_eq!(frames.len(), MOST_FRAMES);
    for (frame, expected) in frames.iter().zip(MOST_FRAMES * 2 + 1..) {
        assert_eq!(frame, &expected.to_le_bytes());
    }
}
