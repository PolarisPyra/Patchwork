//! The byte frames that carry a render's operations to Java.

// Rust guideline compliant 2026-10-09

use std::error::Error;
use std::fmt;

use loom_core::{ElementId, ElementKind, Op, PropValue, Properties, PropsPatch};
use loom_platform::{HostError, Scene};

pub const MAGIC: [u8; 4] = *b"LOOM";
pub const VERSION: u8 = 1;

const INSERT: u8 = 1;
const REMOVE: u8 = 2;
const MOVE: u8 = 3;
const UPDATE: u8 = 4;

const BOOL: u8 = 0;
const INT: u8 = 1;
const FLOAT: u8 = 2;
const TEXT: u8 = 3;
const COLOR: u8 = 4;

/// Why a frame could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    BadMagic,
    UnsupportedVersion(u8),
    Truncated,
    BadTag(u8),
    BadUtf8,
    TooLarge,
    TrailingBytes(usize),
    Rejected(HostError),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => f.write_str("not a Loom frame"),
            Self::UnsupportedVersion(version) => {
                write!(f, "frame version {version} is not supported")
            }
            Self::Truncated => f.write_str("the frame ends early"),
            Self::BadTag(tag) => write!(f, "unknown tag {tag}"),
            Self::BadUtf8 => f.write_str("a string is not UTF-8"),
            Self::TooLarge => f.write_str("a number does not fit this platform"),
            Self::TrailingBytes(count) => write!(f, "{count} bytes follow the last operation"),
            Self::Rejected(error) => write!(f, "the operations do not apply: {error}"),
        }
    }
}

impl Error for FrameError {}

fn kind_tag(kind: ElementKind) -> u8 {
    ElementKind::ALL
        .iter()
        .position(|k| *k == kind)
        .and_then(|i| u8::try_from(i).ok())
        .unwrap_or(u8::MAX)
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn len(&mut self, value: usize) {
        self.u64(u64::try_from(value).unwrap_or(u64::MAX));
    }

    fn str(&mut self, value: &str) {
        self.len(value.len());
        self.0.extend_from_slice(value.as_bytes());
    }

    fn value(&mut self, value: &PropValue) {
        match value {
            PropValue::Bool(b) => {
                self.u8(BOOL);
                self.u8(u8::from(*b));
            }
            PropValue::Int(i) => {
                self.u8(INT);
                self.0.extend_from_slice(&i.to_le_bytes());
            }
            PropValue::Float(x) => {
                self.u8(FLOAT);
                self.u32(x.to_bits());
            }
            PropValue::Text(s) => {
                self.u8(TEXT);
                self.str(s);
            }
            PropValue::Color(c) => {
                self.u8(COLOR);
                self.u32(*c);
            }
        }
    }

    fn props<'a>(&mut self, count: usize, props: impl Iterator<Item = (&'a str, &'a PropValue)>) {
        self.len(count);
        for (name, value) in props {
            self.str(name);
            self.value(value);
        }
    }
}

/// Encodes one render's operations as a frame: the magic, the version, the operation count, then
/// each operation. Numbers are little-endian, lengths and ids 64-bit, strings length-prefixed.
#[must_use]
pub fn encode_frame(ops: &[Op]) -> Vec<u8> {
    let mut w = Writer::default();
    w.0.extend_from_slice(&MAGIC);
    w.u8(VERSION);
    w.len(ops.len());
    for op in ops {
        match op {
            Op::Insert {
                parent,
                index,
                id,
                kind,
                props,
            } => {
                w.u8(INSERT);
                w.u64(parent.map_or(0, ElementId::get));
                w.len(*index);
                w.u64(id.get());
                w.u8(kind_tag(*kind));
                w.props(props.len(), props.iter());
            }
            Op::Remove { id } => {
                w.u8(REMOVE);
                w.u64(id.get());
            }
            Op::Move { parent, id, index } => {
                w.u8(MOVE);
                w.u64(parent.get());
                w.u64(id.get());
                w.len(*index);
            }
            Op::Update { id, patch } => {
                w.u8(UPDATE);
                w.u64(id.get());
                w.props(
                    patch.set.len(),
                    patch.set.iter().map(|(n, v)| (n.as_str(), v)),
                );
                w.len(patch.removed.len());
                for name in &patch.removed {
                    w.str(name);
                }
            }
        }
    }
    w.0
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(FrameError::Truncated)?;
        self.0 = rest;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, FrameError> {
        Ok(self.take::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, FrameError> {
        self.take().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, FrameError> {
        self.take().map(u64::from_le_bytes)
    }

    fn len(&mut self) -> Result<usize, FrameError> {
        usize::try_from(self.u64()?)
            .ok()
            .ok_or(FrameError::TooLarge)
    }

    fn str(&mut self) -> Result<String, FrameError> {
        let len = self.len()?;
        if len > self.0.len() {
            return Err(FrameError::Truncated);
        }
        let (bytes, rest) = self.0.split_at(len);
        self.0 = rest;
        String::from_utf8(bytes.to_vec())
            .ok()
            .ok_or(FrameError::BadUtf8)
    }

    fn value(&mut self) -> Result<PropValue, FrameError> {
        Ok(match self.u8()? {
            BOOL => PropValue::Bool(self.u8()? != 0),
            INT => PropValue::Int(self.take().map(i64::from_le_bytes)?),
            FLOAT => PropValue::Float(f32::from_bits(self.u32()?)),
            TEXT => PropValue::Text(self.str()?),
            COLOR => PropValue::Color(self.u32()?),
            tag => return Err(FrameError::BadTag(tag)),
        })
    }

    fn props(&mut self) -> Result<Vec<(String, PropValue)>, FrameError> {
        let count = self.len()?;
        let mut props = Vec::with_capacity(count.min(self.0.len()));
        for _ in 0..count {
            props.push((self.str()?, self.value()?));
        }
        Ok(props)
    }

    fn op(&mut self) -> Result<Op, FrameError> {
        Ok(match self.u8()? {
            INSERT => {
                let parent = Some(self.u64()?).filter(|p| *p != 0).map(ElementId::new);
                let index = self.len()?;
                let id = ElementId::new(self.u64()?);
                let tag = self.u8()?;
                let kind = *ElementKind::ALL
                    .get(usize::from(tag))
                    .ok_or(FrameError::BadTag(tag))?;
                let props: Properties = self.props()?.into_iter().collect();
                Op::Insert {
                    parent,
                    index,
                    id,
                    kind,
                    props,
                }
            }
            REMOVE => Op::Remove {
                id: ElementId::new(self.u64()?),
            },
            MOVE => Op::Move {
                parent: ElementId::new(self.u64()?),
                id: ElementId::new(self.u64()?),
                index: self.len()?,
            },
            UPDATE => {
                let id = ElementId::new(self.u64()?);
                let set = self.props()?;
                let count = self.len()?;
                let mut removed = Vec::with_capacity(count.min(self.0.len()));
                for _ in 0..count {
                    removed.push(self.str()?);
                }
                Op::Update {
                    id,
                    patch: PropsPatch { set, removed },
                }
            }
            tag => return Err(FrameError::BadTag(tag)),
        })
    }
}

/// Reads a frame back into its operations.
///
/// # Errors
///
/// A [`FrameError`] for anything that is not a whole, well-formed frame.
pub fn decode_frame(bytes: &[u8]) -> Result<Vec<Op>, FrameError> {
    let mut r = Reader(bytes);
    if r.take::<4>()? != MAGIC {
        return Err(FrameError::BadMagic);
    }
    let version = r.u8()?;
    if version != VERSION {
        return Err(FrameError::UnsupportedVersion(version));
    }
    let count = r.len()?;
    let mut ops = Vec::with_capacity(count.min(bytes.len()));
    for _ in 0..count {
        ops.push(r.op()?);
    }
    if r.0.is_empty() {
        Ok(ops)
    } else {
        Err(FrameError::TrailingBytes(r.0.len()))
    }
}

/// Rebuilds the scene Java would hold after applying `frames` in order.
///
/// # Errors
///
/// A [`FrameError`] for a malformed frame or operations that do not apply.
pub fn replay<'a>(frames: impl IntoIterator<Item = &'a [u8]>) -> Result<Scene, FrameError> {
    let mut scene = Scene::new();
    for frame in frames {
        scene
            .apply_all(&decode_frame(frame)?)
            .map_err(FrameError::Rejected)?;
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use loom_core::{Element, ElementId, ElementKind, Op, PropValue, Properties, PropsPatch, Tree};

    use super::{FrameError, VERSION, decode_frame, encode_frame, replay};

    const GOLDEN_FRAME: &[u8] = include_bytes!("../tests/fixtures/frame-v1.bin");
    const GOLDEN_DUMP: &str = include_str!("../tests/fixtures/frame-v1.txt");

    fn golden_ops() -> Vec<Op> {
        let mut ops: Vec<Op> = ElementKind::ALL
            .iter()
            .enumerate()
            .map(|(ix, kind)| Op::Insert {
                parent: (ix > 0).then(|| ElementId::new(1)),
                index: ix.saturating_sub(1),
                id: ElementId::new(u64::try_from(ix).unwrap_or(0) + 1),
                kind: *kind,
                props: Properties::new(),
            })
            .collect();
        ops.push(Op::Insert {
            parent: Some(ElementId::new(1)),
            index: 11,
            id: ElementId::new(1 << 40),
            kind: ElementKind::Text,
            props: [
                ("hidden".to_string(), PropValue::Bool(true)),
                ("max_lines".to_string(), PropValue::Int(-3)),
                ("gap".to_string(), PropValue::Float(4.5)),
                ("text".to_string(), PropValue::Text("héllo 🧵".into())),
                ("background".to_string(), PropValue::Color(0x1122_3380)),
            ]
            .into_iter()
            .collect(),
        });
        ops.push(Op::Move {
            parent: ElementId::new(1),
            id: ElementId::new(3),
            index: 0,
        });
        ops.push(Op::Update {
            id: ElementId::new(4),
            patch: PropsPatch {
                set: vec![("text".into(), PropValue::Text(String::new()))],
                removed: vec!["gap".into(), "hidden".into()],
            },
        });
        ops.push(Op::Remove {
            id: ElementId::new(12),
        });
        ops
    }

    fn dump_value(value: &PropValue) -> String {
        match value {
            PropValue::Bool(b) => format!("bool:{b}"),
            PropValue::Int(i) => format!("int:{i}"),
            PropValue::Float(x) => format!("float:{x:?}"),
            PropValue::Text(s) => format!("text:{s}"),
            PropValue::Color(c) => format!("color:{:08x}", c.rotate_right(8)),
        }
    }

    fn dump(ops: &[Op]) -> String {
        let mut out = String::new();
        for op in ops {
            let line = match op {
                Op::Insert {
                    parent,
                    index,
                    id,
                    kind,
                    props,
                } => {
                    let mut line = format!(
                        "insert parent={} index={index} id={} kind={}\n",
                        parent.map_or(0, ElementId::get),
                        id.get(),
                        super::kind_tag(*kind)
                    );
                    for (name, value) in props.iter() {
                        let _ = writeln!(line, "  set {name}={}", dump_value(value));
                    }
                    line
                }
                Op::Remove { id } => format!("remove id={}\n", id.get()),
                Op::Move { parent, id, index } => {
                    format!(
                        "move parent={} id={} index={index}\n",
                        parent.get(),
                        id.get()
                    )
                }
                Op::Update { id, patch } => {
                    let mut line = format!("update id={}\n", id.get());
                    for (name, value) in &patch.set {
                        let _ = writeln!(line, "  set {name}={}", dump_value(value));
                    }
                    for name in &patch.removed {
                        let _ = writeln!(line, "  unset {name}");
                    }
                    line
                }
            };
            out.push_str(&line);
        }
        out
    }

    #[test]
    fn the_golden_frame_java_reads_is_what_rust_writes() {
        let frame = encode_frame(&golden_ops());
        if std::env::var_os("LOOM_BLESS").is_some() {
            let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
            std::fs::write(format!("{dir}/frame-v1.bin"), &frame)
                .expect("the frame fixture is written");
            std::fs::write(format!("{dir}/frame-v1.txt"), dump(&golden_ops()))
                .expect("the dump fixture is written");
            return;
        }
        assert_eq!(
            frame, GOLDEN_FRAME,
            "the frame format changed: bump VERSION"
        );
        assert_eq!(
            decode_frame(GOLDEN_FRAME).map(|ops| dump(&ops)),
            Ok(GOLDEN_DUMP.to_string())
        );
    }

    fn ops() -> (Vec<Op>, Vec<Op>) {
        let mut tree = Tree::new();
        let first = tree.render(
            &Element::new(ElementKind::Stack)
                .with_prop("gap", 4.5_f32)
                .with_prop("hidden", false)
                .with_prop("tint", PropValue::Color(0xff00_00ff))
                .with_children(["a", "b", "ü"].map(|k| {
                    Element::new(ElementKind::Text)
                        .with_key(k)
                        .with_prop("text", k)
                        .with_prop("n", -3)
                })),
        );
        let second = tree.render(
            &Element::new(ElementKind::Stack).with_children(["ü", "a"].map(|k| {
                Element::new(ElementKind::Text)
                    .with_key(k)
                    .with_prop("text", k)
            })),
        );
        (first.ops, second.ops)
    }

    #[test]
    fn frames_round_trip_every_operation_and_value() {
        let (first, second) = ops();
        assert_eq!(decode_frame(&encode_frame(&first)), Ok(first.clone()));
        assert_eq!(decode_frame(&encode_frame(&second)), Ok(second.clone()));
        assert!(second.iter().any(|op| matches!(op, Op::Move { .. })));
        assert!(second.iter().any(|op| matches!(op, Op::Update { .. })));
        let scene = replay([
            encode_frame(&first).as_slice(),
            encode_frame(&second).as_slice(),
        ]);
        assert_eq!(scene.map(|s| s.len()), Ok(3));
    }

    #[test]
    fn malformed_frames_are_turned_down() {
        let (first, _) = ops();
        let frame = encode_frame(&first);
        assert_eq!(decode_frame(b"NOPE\x01"), Err(FrameError::BadMagic));
        let mut versioned = frame.clone();
        versioned[4] = VERSION + 1;
        assert_eq!(
            decode_frame(&versioned),
            Err(FrameError::UnsupportedVersion(VERSION + 1))
        );
        assert_eq!(
            decode_frame(&frame[..frame.len() - 1]),
            Err(FrameError::Truncated)
        );
        let mut longer = frame.clone();
        longer.push(0);
        assert_eq!(decode_frame(&longer), Err(FrameError::TrailingBytes(1)));
        let mut tagged = frame;
        tagged[13] = 99;
        assert_eq!(decode_frame(&tagged), Err(FrameError::BadTag(99)));
    }
}
