//! Memory shared with the window system, for browsers that draw without a GPU.

// Rust guideline compliant 2026-10-09

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use memmap2::MmapMut;
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};

/// Bytes in a pixel of every format the browser is offered.
pub(super) const PIXEL: usize = 4;

/// A picture in the browser's own memory.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pixels<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) width: usize,
    pub(super) height: usize,
    /// Bytes from one row to the next.
    pub(super) stride: usize,
    /// Whether the alpha of each pixel means anything.
    pub(super) alpha: bool,
}

/// A block of memory that another process can map.
#[derive(Debug)]
pub(super) struct Shared {
    file: OwnedFd,
    map: MmapMut,
}

impl Shared {
    /// Allocates `size` bytes.
    pub(super) fn new(size: usize) -> io::Result<Self> {
        let file = memfd_create("patchwork-page", MemfdFlags::CLOEXEC)?;
        ftruncate(&file, size as u64)?;
        #[expect(unsafe_code, reason = "mapping a file has no safe form")]
        // SAFETY: the file was made above, is this long, and is only ever read by the window
        // system it is shared with, so nothing shrinks it or writes to it under the map.
        let map = unsafe { MmapMut::map_mut(&file)? };
        Ok(Self { file, map })
    }

    /// The file behind the memory, to hand over.
    pub(super) fn file(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }

    /// Copies `pixels` in, with rows packed together.
    pub(super) fn fill(&mut self, pixels: &Pixels<'_>) {
        let row = pixels.width * PIXEL;
        for (to, from) in self
            .map
            .chunks_exact_mut(row)
            .zip(pixels.bytes.chunks(pixels.stride))
            .take(pixels.height)
        {
            let Some(from) = from.get(..row) else { break };
            to.copy_from_slice(from);
        }
    }
}
