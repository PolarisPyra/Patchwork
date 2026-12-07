use loom_core::{ElementId, ElementKind, Op, PropValue};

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
