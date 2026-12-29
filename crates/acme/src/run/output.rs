//! Where the bytes go. From ACME's `output.c`.

use std::rc::Rc;

use super::symbols::PseudoPc;
use super::{Chunk, Instruction, Location, Record, Skip};

/// The end of the memory that a program can fill, as in ACME.
pub(super) const MEMORY_SIZE: i64 = 0x100_0000;

/// The address that ACME goes on with if a program has none.
const FALLBACK: i32 = 0x200;

/// Something to say about where the bytes go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trouble {
    /// The program has not said where its bytes go.
    NoAddress,
    /// The bytes start inside other ones.
    StartsInside,
    /// The bytes reach other ones.
    Reaches,
    /// The address is less than 0. ACME stops.
    Negative,
    /// The memory is full. ACME stops.
    Full,
    /// The last pass writes past the end of the one before it. ACME has no room for that.
    Grown,
}

#[derive(Debug)]
pub(super) struct Output {
    /// Whether to keep the bytes, which ACME does only in its last pass.
    pub(super) is_kept: bool,
    /// The end of the bytes in the pass before the last one.
    room: i64,
    pub(super) record: Record,
    /// Where the next byte goes. Nothing if the program has not said yet.
    at: Option<i64>,
    program_counter: i32,
    /// How much of the statement is written. The program counter changes only after it.
    statement_size: i32,
    pub(super) pseudopc: Rc<PseudoPc>,
    pub(super) xor: u8,
    /// The parts that are written, in order: where each one starts, and its size.
    segments: Vec<(i64, i64)>,
    segment_start: Option<i64>,
    segment_limit: i64,
    is_invisible: bool,
    lowest: i64,
    highest: i64,
    pub(super) file_start: Option<i64>,
    pub(super) file_limit: Option<i64>,
}

impl Output {
    /// Starts a pass. `room` is for the last one, and says how far the one before it got.
    pub(super) fn new(room: Option<i64>) -> Self {
        Self {
            is_kept: room.is_some(),
            room: room.unwrap_or(MEMORY_SIZE),
            record: Record::default(),
            at: None,
            program_counter: 0,
            statement_size: 0,
            pseudopc: Rc::new(PseudoPc {
                outer: None,
                offset: 0,
            }),
            xor: 0,
            segments: Vec::new(),
            segment_start: None,
            segment_limit: MEMORY_SIZE,
            is_invisible: false,
            lowest: MEMORY_SIZE,
            highest: -1,
            file_start: None,
            file_limit: None,
        }
    }

    /// Returns the address of the statement, if there is one.
    pub(super) fn program_counter(&self) -> Option<i32> {
        self.at.map(|_| self.program_counter)
    }

    pub(super) fn end_statement(&mut self) {
        self.program_counter = self.program_counter.wrapping_add(self.statement_size);
        self.statement_size = 0;
    }

    /// Returns the end of the highest byte. ACME reads the program again if it changes.
    pub(super) fn size(&self) -> Option<i64> {
        (self.highest >= self.lowest).then_some(self.highest + 1)
    }

    /// Returns the addresses that go into the file.
    pub(super) fn file_range(&self) -> std::ops::Range<i64> {
        let start = self.file_start.unwrap_or(self.lowest);
        let end = self.file_limit.unwrap_or(self.highest + 1);
        if end <= start { 0..0 } else { start..end }
    }

    /// Changes the address of what follows.
    pub(super) fn set_address(
        &mut self,
        address: i32,
        is_overlay: bool,
        is_invisible: bool,
        troubles: &mut Vec<Trouble>,
    ) {
        self.end_segment();
        let at = match self.at {
            Some(at) => at + i64::from(address) - i64::from(self.program_counter),
            None => i64::from(address),
        };
        self.program_counter = address;
        self.at = Some(at);
        if at < 0 {
            troubles.push(Trouble::Negative);
        } else if at >= MEMORY_SIZE {
            troubles.push(Trouble::Full);
        }
        self.segment_start = Some(at);
        self.is_invisible = is_invisible;
        let is_inside = |&(start, size): &(i64, i64)| start <= at && start + size > at;
        if !is_overlay && self.segments.iter().any(is_inside) {
            troubles.push(Trouble::StartsInside);
        }
        self.segment_limit = self.limit_after(at);
    }

    fn end_segment(&mut self) {
        let (Some(start), Some(at)) = (self.segment_start, self.at) else {
            return;
        };
        if self.is_invisible || at == start {
            return;
        }
        let new = (start, at - start);
        let place = self.segments.partition_point(|one| *one < new);
        self.segments.insert(place, new);
    }

    fn limit_after(&self, at: i64) -> i64 {
        let next = self.segments.partition_point(|one| one.0 <= at);
        self.segments.get(next).map_or(MEMORY_SIZE, |one| one.0)
    }

    /// Returns where the next byte goes. A program that has not said gets an address.
    pub(super) fn place(&mut self, troubles: &mut Vec<Trouble>) -> i64 {
        if self.at.is_none() {
            troubles.push(Trouble::NoAddress);
            self.set_address(FALLBACK, false, false, troubles);
        }
        self.at.unwrap_or(0)
    }

    /// Returns the address in memory, if the program has said where it starts.
    pub(super) fn real_address(&self) -> Option<u32> {
        self.at.and_then(|at| u32::try_from(at).ok())
    }

    pub(super) fn write(
        &mut self,
        bytes: &[u8],
        instruction: Option<Instruction<'static>>,
        location: &Location,
        troubles: &mut Vec<Trouble>,
    ) {
        if bytes.is_empty() {
            return;
        }
        let start = self.place(troubles);
        let len = i64::try_from(bytes.len()).unwrap_or(MEMORY_SIZE);
        let end = start + len;
        while end > self.segment_limit {
            if self.segment_limit >= MEMORY_SIZE {
                troubles.push(Trouble::Full);
                return;
            }
            troubles.push(Trouble::Reaches);
            self.segment_limit = self.limit_after(self.segment_limit.max(start));
        }
        if end > self.room {
            troubles.push(Trouble::Grown);
            return;
        }
        self.lowest = self.lowest.min(start);
        self.highest = self.highest.max(end - 1);
        if self.is_kept {
            self.record.write(Chunk {
                address: u32::try_from(start).unwrap_or(0),
                program_counter: self.program_counter.wrapping_add(self.statement_size),
                bytes: bytes.iter().map(|byte| byte ^ self.xor).collect(),
                instruction,
                location: location.clone(),
            });
        }
        self.advance(len);
    }

    pub(super) fn skip(&mut self, count: i32, location: Location, troubles: &mut Vec<Trouble>) {
        if count > 0 {
            let start = self.place(troubles);
            if self.is_kept {
                self.record.skip(Skip {
                    address: u32::try_from(start).unwrap_or(0),
                    program_counter: self.program_counter.wrapping_add(self.statement_size),
                    size: count.unsigned_abs(),
                    location,
                });
            }
            self.advance(i64::from(count));
        }
    }

    fn advance(&mut self, len: i64) {
        self.at = self.at.map(|at| at + len);
        let len = i32::try_from(len).unwrap_or(i32::MAX);
        self.statement_size = self.statement_size.wrapping_add(len);
    }

    /// Starts a `!pseudopc` block.
    pub(super) fn start_pseudopc(&mut self, address: i32, troubles: &mut Vec<Trouble>) {
        self.place(troubles);
        self.pseudopc = Rc::new(PseudoPc {
            outer: Some(Rc::clone(&self.pseudopc)),
            offset: address.wrapping_sub(self.program_counter),
        });
        self.program_counter = address;
    }

    /// Ends a `!pseudopc` block.
    pub(super) fn end_pseudopc(&mut self) {
        if let Some(outer) = self.pseudopc.outer.clone() {
            self.program_counter = self.program_counter.wrapping_sub(self.pseudopc.offset);
            self.pseudopc = outer;
        }
    }
}
