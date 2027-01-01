//! A small port of Leyline's worklet ABI: worklets read keyed inputs, write numbered slots and
//! keyed outputs, and emit typed output records that become a compact command stream.
//!
//! The helper behaviour follows the engine functions recovered from `libapp.so`: reading an
//! input key (`0x3ed6404`), writing an output record (`0x3ed66ec`), the eight-slot cache
//! (`0x3ed60c8`) and the keyed output map (`0x3ed69e4`). The worklet equations here are this
//! workspace's own where the compiled bodies were only partly recovered.

use std::collections::BTreeMap;
use std::fmt;

/// The opcodes a worklet's commands are written with.
pub mod opcode {
    /// A one-word keyed value: `[KEY, word]`.
    pub const KEY: u32 = 0x0a;
    /// A packed keyed float: `[PACKED, header | key, bits]`.
    pub const PACKED: u32 = 0x0c;
    /// A three-word record: `[TRIPLE, first, second, bits]`.
    pub const TRIPLE: u32 = 0x05;
    /// A slot-keyed float: `[SLOT, slot, bits]`.
    pub const SLOT: u32 = 0x0b;
    /// A keyed float written as a record of its own: `[KEYED, key, bits]`.
    pub const KEYED: u32 = 0x0e;
    /// Asks for another evaluation: `[SIGNAL]`.
    pub const SIGNAL: u32 = 0x0d;
    /// A bare tag: `[TAG]`.
    pub const TAG: u32 = 0x21;
}

/// How many numbered slots a context keeps.
pub const SLOTS: usize = 8;

/// The output numbers built-in worklets write as their triple's second word.
pub mod output {
    /// A press feedback value.
    pub const PRESS_LOOK: u32 = 7;
    /// The keyboard pad, clamped to the keyboard height.
    pub const KEYBOARD_PAD: u32 = 17;
}

/// The input keys the built-in worklets read.
pub mod keys {
    /// The value being tracked, such as the keyboard height in dp.
    pub const VALUE: u32 = 1;
    /// A clock in milliseconds.
    pub const TIME: u32 = 2;
    /// How far a press has gone, from 0 to 1.
    pub const PRESS: u32 = 3;
    /// A position, such as a drag's offset in dp.
    pub const POSITION: u32 = 4;
    /// A velocity in dp per second.
    pub const VELOCITY: u32 = 5;
    /// A rest style value, such as a button at rest.
    pub const REST: u32 = 6;
}

/// One typed record a worklet writes, by the output writer's types 1 through 7.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutputRecord {
    /// Type 1: one keyed word.
    Key { word: u32 },
    /// Type 2: a packed keyed float.
    Packed { key: u32, value: f32 },
    /// Type 3: three words, first the context's own number, then the output id and the value.
    Triple { first: u32, second: u32, value: f32 },
    /// Type 4: a slot-keyed float.
    Slot { slot: u32, value: f32 },
    /// Type 5: a keyed float written as a record of its own.
    Keyed { key: u32, value: f32 },
    /// Type 6: a bare signal asking for another evaluation.
    Signal,
    /// Type 7: a bare tag.
    Tag,
}

/// An event record a worklet sends its app: `key` names the event and `value` carries how far
/// it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventRecord {
    pub kind: u32,
    pub key: u32,
    pub value: f32,
}

/// The fields of one worklet evaluation's input record, at the positions `keyboard_pad` reads:
/// keys are `-1` when absent.
#[derive(Debug, Clone, PartialEq)]
pub struct InputRecord {
    /// The input key whose value is tracked (`+0x1c`).
    pub key: u32,
    /// An event's trigger key, or `-1` (`+0x20`).
    pub event_in: i32,
    /// The key the event goes out under, or `-1` (`+0x24`).
    pub event_out: i32,
    /// The event's mode (`+0x28`).
    pub mode: i32,
    /// A target or second value (`+0x2c`).
    pub target: f32,
    /// An offset taken off the tracked value (`+0x30`).
    pub offset: f32,
    /// A speed in value per second (`+0x34`).
    pub speed: f32,
    /// A floor or slop (`+0x38`).
    pub floor: f32,
    /// A gate key, or zero (`+0x3c`).
    pub gate_key: u32,
    /// A count (`+0x40`).
    pub count: i32,
    /// A second input key (`+0x44`).
    pub extra_key: u32,
    /// An offset taken off the second input (`+0x48`).
    pub extra_offset: f32,
    /// Flag bits (`+0x4c`).
    pub flags: u8,
}

impl Default for InputRecord {
    fn default() -> Self {
        Self {
            key: keys::VALUE,
            event_in: -1,
            event_out: -1,
            mode: 0,
            target: 0.0,
            offset: 0.0,
            speed: 0.0,
            floor: 0.0,
            gate_key: 0,
            count: 0,
            extra_key: 0,
            extra_offset: 0.0,
            flags: 0,
        }
    }
}

/// The context one worklet instance runs in: keyed inputs, numbered slots, keyed outputs,
/// keyframes, events and the output command stream.
#[derive(Debug, Clone)]
pub struct WorkletContext {
    id: u32,
    inputs: BTreeMap<u32, f32>,
    slots: [f32; SLOTS],
    keys: BTreeMap<u32, f32>,
    keyframes: Vec<(f32, f32)>,
    commands: Vec<u32>,
    events: Vec<EventRecord>,
    dirty: u32,
}

impl WorkletContext {
    /// A context whose worklet is numbered `id`.
    #[must_use]
    pub fn new(id: u32) -> Self {
        Self {
            id,
            inputs: BTreeMap::new(),
            slots: [0.0; SLOTS],
            keys: BTreeMap::new(),
            keyframes: Vec::new(),
            commands: Vec::new(),
            events: Vec::new(),
            dirty: 0,
        }
    }

    /// The context's own number, written first in its triple records.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Sets the input `key` to `value`.
    pub fn set_input(&mut self, key: u32, value: f32) {
        self.inputs.insert(key, value);
    }

    /// Forgets every input.
    pub fn clear_inputs(&mut self) {
        self.inputs.clear();
    }

    /// Reads input `key`, as `0x3ed6404` does: an absent key reads as zero.
    #[must_use]
    pub fn read(&self, key: u32) -> f32 {
        self.inputs.get(&key).copied().unwrap_or(0.0)
    }

    /// Slot `index`'s last value.
    #[must_use]
    pub fn slot(&self, index: usize) -> f32 {
        self.slots.get(index).copied().unwrap_or(0.0)
    }

    /// Writes a slot through its cache, as `0x3ed60c8` does: an index past the slots, or a value
    /// with the same bits as the cached one, writes nothing.
    pub fn set_slot(&mut self, index: usize, value: f32) {
        let Some(cached) = self.slots.get_mut(index) else {
            return;
        };
        if cached.to_bits() == value.to_bits() {
            return;
        }
        *cached = value;
        self.write(OutputRecord::Slot {
            slot: u32::try_from(index).unwrap_or(u32::MAX),
            value,
        });
    }

    /// Writes `record` into the command stream, as `0x3ed66ec` writes its seven record types.
    pub fn write(&mut self, record: OutputRecord) {
        match record {
            OutputRecord::Key { word } => {
                self.commands.extend_from_slice(&[opcode::KEY, word]);
            }
            OutputRecord::Packed { key, value } => {
                self.commands.extend_from_slice(&[
                    opcode::PACKED,
                    0x8000_0000 | (key & 0x7fff_ffff),
                    value.to_bits(),
                ]);
            }
            OutputRecord::Triple {
                first,
                second,
                value,
            } => {
                self.commands
                    .extend_from_slice(&[opcode::TRIPLE, first, second, value.to_bits()]);
            }
            OutputRecord::Slot { slot, value } => {
                self.commands
                    .extend_from_slice(&[opcode::SLOT, slot, value.to_bits()]);
            }
            OutputRecord::Keyed { key, value } => {
                self.commands
                    .extend_from_slice(&[opcode::KEYED, key, value.to_bits()]);
            }
            OutputRecord::Signal => self.commands.push(opcode::SIGNAL),
            OutputRecord::Tag => self.commands.push(opcode::TAG),
        }
    }

    /// Sets keyed output `key`, as `0x3ed69e4` does, returning whether its value changed.
    pub fn set_key(&mut self, key: u32, value: f32) -> bool {
        match self.keys.insert(key, value) {
            Some(old) => old.to_bits() != value.to_bits(),
            None => true,
        }
    }

    /// Keyed output `key`'s last value.
    #[must_use]
    pub fn key(&self, key: u32) -> Option<f32> {
        self.keys.get(&key).copied()
    }

    /// Sets the keyframes the keyframes worklet samples: `(time in ms, value)` pairs.
    pub fn set_keyframes(&mut self, frames: impl IntoIterator<Item = (f32, f32)>) {
        self.keyframes = frames.into_iter().collect();
    }

    /// The keyframes set on this context.
    #[must_use]
    pub fn keyframes(&self) -> &[(f32, f32)] {
        &self.keyframes
    }

    /// Records an event for the app.
    pub fn emit(&mut self, event: EventRecord) {
        self.events.push(event);
    }

    /// Sets bit `bit` of the context's dirty mask.
    pub fn mark_dirty(&mut self, bit: u32) {
        self.dirty |= 1_u32 << bit.min(31);
    }

    /// The context's dirty mask.
    #[must_use]
    pub fn dirty(&self) -> u32 {
        self.dirty
    }

    /// Takes the commands written since the last call.
    #[must_use]
    pub fn take_commands(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.commands)
    }

    /// Takes the events emitted since the last call.
    #[must_use]
    pub fn take_events(&mut self) -> Vec<EventRecord> {
        std::mem::take(&mut self.events)
    }
}

/// One worklet's evaluation: reads its context and applies one input record.
pub trait Worklet {
    /// Evaluates the worklet once for `input`.
    fn evaluate(&mut self, ctx: &mut WorkletContext, input: &InputRecord);
}

/// One registered worklet: its name, the registry's 64-bit hash and 128-bit identity, and how
/// to build it.
#[derive(Debug, Clone, Copy)]
pub struct WorkletKind {
    pub name: &'static str,
    /// The registry hash, or zero when not recovered.
    pub hash: u64,
    /// The accessor's 128-bit identity, or zero when not recovered.
    pub identity: u128,
    pub make: fn() -> Box<dyn Worklet>,
}

/// The `press_look` worklet: lerps between a rest and a pressed value by how far a press has
/// gone, clamped to zero and one, and writes it as output 7.
///
/// The recovered body reads the press fraction and both style values, computes
/// `rest + press * (pressed - rest)` and writes the triple record.
#[derive(Debug, Default)]
pub struct PressLook;

impl Worklet for PressLook {
    fn evaluate(&mut self, ctx: &mut WorkletContext, input: &InputRecord) {
        let press = ctx.read(keys::PRESS).clamp(0.0, 1.0);
        let pressed = ctx.read(input.key);
        let rest_raw = ctx.read(keys::REST);
        let rest = if rest_raw.is_finite() {
            rest_raw.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let target = if pressed.is_finite() { pressed } else { 1.0 };
        let value = (rest + press * (target - rest)).clamp(0.0, 1.0);
        ctx.set_slot(1, value);
        ctx.write(OutputRecord::Triple {
            first: ctx.id(),
            second: output::PRESS_LOOK,
            value,
        });
    }
}

/// The `keyboard_pad` worklet: keeps the keyboard height and a pad in slots 1 and 5, republishes
/// an event pair, and clamps its final triple value to the keyboard height.
///
/// The recovered body keeps the pad `max(height - offset, 0)`, republishes the event pair when
/// both event keys are set, gates on a speed and a gate key, and clamps its final triple value to
/// the keyboard height. This port follows those parts and leaves the exact speed branches as a
/// change gate.
#[derive(Debug, Default)]
pub struct KeyboardPad;

impl Worklet for KeyboardPad {
    fn evaluate(&mut self, ctx: &mut WorkletContext, input: &InputRecord) {
        let height = ctx.read(input.key);
        let pad = (height - input.offset).max(0.0);
        let now = ctx.read(keys::TIME);
        ctx.set_slot(1, height);
        ctx.set_slot(2, now);
        ctx.set_slot(3, now);
        ctx.set_slot(4, f32::NAN);
        ctx.set_slot(5, pad);
        if input.event_in >= 0
            && input.event_out >= 0
            && let Ok(trigger_key) = u32::try_from(input.event_in)
        {
            let trigger = ctx.read(trigger_key);
            if trigger >= 0.0 {
                let reached = (trigger - input.offset).max(0.0);
                ctx.set_slot(4, reached);
                ctx.emit(EventRecord {
                    kind: u32::try_from(input.mode).unwrap_or(0),
                    key: u32::try_from(input.event_out).unwrap_or(0),
                    value: reached,
                });
            }
        }
        if input.flags & 1 != 0 {
            ctx.mark_dirty(4);
            ctx.write(OutputRecord::Signal);
        }
        if input.speed > 0.0 && height > 0.0 && input.count != 0 {
            let gate = if input.gate_key == 0 {
                now - ctx.slot(2) >= 1000.0
            } else {
                ctx.read(input.gate_key) >= 0.5
            };
            if gate {
                ctx.write(OutputRecord::Keyed {
                    key: ctx.id(),
                    value: pad,
                });
            }
        }
        let tail = ctx.read(input.extra_key) - input.extra_offset + input.target + pad;
        let value = tail.max(height);
        ctx.write(OutputRecord::Triple {
            first: ctx.id(),
            second: output::KEYBOARD_PAD,
            value,
        });
    }
}

/// The builtin `keyframes` worklet: samples the context's keyframes at the time input and writes
/// slot 0, holding the ends.
#[derive(Debug, Default)]
pub struct KeyframesSample;

impl Worklet for KeyframesSample {
    fn evaluate(&mut self, ctx: &mut WorkletContext, input: &InputRecord) {
        let time = ctx.read(keys::TIME);
        let frames = ctx.keyframes();
        let value = if frames.is_empty() {
            ctx.read(input.key)
        } else if frames.len() == 1 || time <= frames[0].0 {
            frames[0].1
        } else if time >= frames[frames.len() - 1].0 {
            frames[frames.len() - 1].1
        } else {
            let mut sampled = frames[frames.len() - 1].1;
            for pair in frames.windows(2) {
                let (t0, v0) = pair[0];
                let (t1, v1) = pair[1];
                if time <= t1 {
                    let span = (t1 - t0).max(f32::EPSILON);
                    let t = ((time - t0) / span).clamp(0.0, 1.0);
                    sampled = v0 + (v1 - v0) * t;
                    break;
                }
            }
            sampled
        };
        ctx.set_slot(0, value);
    }
}

/// The builtin `drag_snap` worklet: projects a drag forward by its velocity and snaps it to the
/// nearest snap point within the input's floor, writing slot 2, the position key and a signal.
#[derive(Debug, Default)]
pub struct DragSnap;

impl Worklet for DragSnap {
    fn evaluate(&mut self, ctx: &mut WorkletContext, input: &InputRecord) {
        let position = ctx.read(keys::POSITION);
        let velocity = ctx.read(keys::VELOCITY);
        let projection = input.target.max(0.0);
        let slop = if input.floor > 0.0 {
            input.floor
        } else {
            f32::INFINITY
        };
        let projected = position + velocity * projection;
        let mut snapped = projected;
        let mut nearest = f32::INFINITY;
        for &(_, point) in ctx.keyframes() {
            let distance = (point - projected).abs();
            if distance < nearest && distance <= slop {
                snapped = point;
                nearest = distance;
            }
        }
        ctx.set_slot(2, snapped);
        ctx.set_key(keys::POSITION, snapped);
        ctx.write(OutputRecord::Signal);
    }
}

/// The built-in worklets, with the registry hashes and accessor identities recovered from
/// `libapp.so`; an identity of zero was not recovered.
pub static BUILTINS: [WorkletKind; 4] = [
    WorkletKind {
        name: "libdiscord_worklets::builtin::keyframes",
        hash: 0xea7c_9b07_ed69_727e,
        identity: 0,
        make: || Box::new(KeyframesSample),
    },
    WorkletKind {
        name: "libdiscord_worklets::builtin::drag_snap",
        hash: 0xfb89_ec49_11de_3390,
        identity: 0x2f1b_19ae_ee46_8917_8442_855c_7848_44f8,
        make: || Box::new(DragSnap),
    },
    WorkletKind {
        name: "libdiscord_motion_kit::press::press_look",
        hash: 0xd6c5_a023_3b9f_a1cc,
        identity: 0xd5fd_f618_e7b5_cc9e_27bd_6d6b_8ada_1177,
        make: || Box::new(PressLook),
    },
    WorkletKind {
        name: "libdiscord_motion_kit::keyboard_follow::keyboard_pad",
        hash: 0x083c_ce19_0fd3_0db4,
        identity: 0xee89_b036_9160_18ef_e87d_eed4_4043_a7a0,
        make: || Box::new(KeyboardPad),
    },
];

/// The built-in worklet named `name`, or `None` when it is not one of them.
#[must_use]
pub fn builtin(name: &str) -> Option<&'static WorkletKind> {
    BUILTINS.iter().find(|kind| kind.name == name)
}

/// One worklet running in its context, with its current input record.
pub struct Running {
    kind: &'static WorkletKind,
    worklet: Box<dyn Worklet>,
    context: WorkletContext,
    input: InputRecord,
}

impl Running {
    /// Starts `kind`'s worklet in a context numbered `id`.
    #[must_use]
    pub fn new(kind: &'static WorkletKind, id: u32) -> Self {
        Self {
            kind,
            worklet: (kind.make)(),
            context: WorkletContext::new(id),
            input: InputRecord::default(),
        }
    }

    /// The worklet's registration.
    #[must_use]
    pub fn kind(&self) -> &'static WorkletKind {
        self.kind
    }

    /// The worklet's context.
    #[must_use]
    pub fn context(&self) -> &WorkletContext {
        &self.context
    }

    /// The worklet's context, to change.
    pub fn context_mut(&mut self) -> &mut WorkletContext {
        &mut self.context
    }

    /// The input record the next evaluation uses.
    pub fn input_mut(&mut self) -> &mut InputRecord {
        &mut self.input
    }

    /// Evaluates the worklet for its current input and returns the commands it wrote.
    pub fn evaluate(&mut self) -> Vec<u32> {
        let Self {
            worklet,
            context,
            input,
            ..
        } = self;
        worklet.evaluate(context, input);
        context.take_commands()
    }
}

impl fmt::Debug for Running {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Running")
            .field("name", &self.kind.name)
            .field("input", &self.input)
            .finish_non_exhaustive()
    }
}
