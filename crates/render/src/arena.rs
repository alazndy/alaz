//! Vertex memory for the chunk meshes, cut from a few big GPU buffers.
//!
//! Making a vertex buffer of its own for every chunk costs the driver up to 20 ms a time, and so does the temporary
//! buffer `queue.write_buffer` makes for each write. Here the big pages are made once, and a chunk's mesh is copied
//! into a slice of one through a staging belt, whose buffers are kept and used again (`ChunkUploader`).

use std::sync::{Arc, Mutex};

/// Size of one page. A mesh larger than that gets a page of its own.
const PAGE_BYTES: u64 = 8 << 20;
/// Pages made when the renderer starts, so that the first chunks do not pay for them.
const FIRST_PAGES: usize = 4;
/// Slices start at multiples of this (above the 4 bytes `write_buffer` needs, and friendly to caches).
const ALIGN: u64 = 256;

/// The free stretches of one page, by offset. Neighbours are joined again when a stretch is given back.
struct FreeList {
    free: Vec<(u64, u64)>,
}

impl FreeList {
    fn new(size: u64) -> FreeList {
        FreeList { free: vec![(0, size)] }
    }

    /// First fit. `size` is a multiple of ALIGN.
    fn take(&mut self, size: u64) -> Option<u64> {
        let i = self.free.iter().position(|&(_, len)| len >= size)?;
        let (offset, len) = self.free[i];
        if len == size {
            self.free.remove(i);
        } else {
            self.free[i] = (offset + size, len - size);
        }
        Some(offset)
    }

    fn give_back(&mut self, offset: u64, size: u64) {
        let at = self.free.partition_point(|&(o, _)| o < offset);
        self.free.insert(at, (offset, size));
        if at + 1 < self.free.len() && self.free[at].0 + self.free[at].1 == self.free[at + 1].0 {
            self.free[at].1 += self.free[at + 1].1;
            self.free.remove(at + 1);
        }
        if at > 0 && self.free[at - 1].0 + self.free[at - 1].1 == self.free[at].0 {
            self.free[at - 1].1 += self.free[at].1;
            self.free.remove(at);
        }
    }
}

struct Page {
    buffer: Arc<wgpu::Buffer>,
    list: FreeList,
}

type Pages = Arc<Mutex<Vec<Page>>>;

fn lock(pages: &Pages) -> std::sync::MutexGuard<'_, Vec<Page>> {
    pages.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub(crate) struct VertexArena {
    device: wgpu::Device,
    pages: Pages,
}

impl VertexArena {
    pub(crate) fn new(device: &wgpu::Device) -> VertexArena {
        let arena = VertexArena { device: device.clone(), pages: Arc::default() };
        {
            let mut pages = lock(&arena.pages);
            for _ in 0..FIRST_PAGES {
                pages.push(arena.new_page(PAGE_BYTES));
            }
        }
        arena
    }

    fn new_page(&self, size: u64) -> Page {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("vertex arena"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Page { buffer: Arc::new(buffer), list: FreeList::new(size) }
    }

    /// Reserves room for `len` bytes (whole vertices, `count` of them). The bytes go in through `ChunkUploader::write`.
    pub(crate) fn alloc(&self, len: u64, count: u32) -> GpuMesh {
        let size = len.div_ceil(ALIGN) * ALIGN;
        let (page, offset, buffer) = {
            let mut pages = lock(&self.pages);
            let found = pages.iter_mut().enumerate().find_map(|(i, p)| p.list.take(size).map(|o| (i, o)));
            let (i, offset) = found.unwrap_or_else(|| {
                // (made while the lock is held: the others wait for it instead of each making a page)
                let mut page = self.new_page(PAGE_BYTES.max(size));
                let offset = page.list.take(size).expect("a page made for this mesh holds it");
                pages.push(page);
                (pages.len() - 1, offset)
            });
            (i, offset, Arc::clone(&pages[i].buffer))
        };
        GpuMesh { buffer, offset, bytes: len, size, count, page, pages: Arc::clone(&self.pages) }
    }
}

/// A mesh in the arena. Its stretch goes back to the arena when this is dropped.
pub(crate) struct GpuMesh {
    buffer: Arc<wgpu::Buffer>,
    offset: u64,
    bytes: u64,
    size: u64,
    pub(crate) count: u32,
    page: usize,
    pages: Pages,
}

impl GpuMesh {
    pub(crate) fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.offset..self.offset + self.bytes)
    }
}

impl Drop for GpuMesh {
    fn drop(&mut self) {
        lock(&self.pages)[self.page].list.give_back(self.offset, self.size);
    }
}

/// Copies meshes into the arena. The copies are recorded in one encoder and sent by `flush`.
pub(crate) struct ChunkUploader {
    device: wgpu::Device,
    queue: wgpu::Queue,
    belt: wgpu::util::StagingBelt,
    encoder: Option<wgpu::CommandEncoder>,
}

impl ChunkUploader {
    /// Bigger than one chunk's mesh, so a write never needs a buffer of its own.
    const BELT_CHUNK: u64 = 4 << 20;

    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> ChunkUploader {
        ChunkUploader { device: device.clone(), queue: queue.clone(), belt: wgpu::util::StagingBelt::new(device.clone(), Self::BELT_CHUNK), encoder: None }
    }

    pub(crate) fn write(&mut self, mesh: &GpuMesh, bytes: &[u8]) {
        let encoder = self.encoder.get_or_insert_with(|| self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("chunk upload") }));
        let size = wgpu::BufferSize::new(bytes.len() as u64).expect("a mesh is never empty here");
        self.belt.write_buffer(encoder, &mesh.buffer, mesh.offset, size).copy_from_slice(bytes);
    }

    /// Sends the copies made so far. What is drawn after this sees them. (Called at the start of a frame: a submit
    /// made right after a picture was presented waits for the display, 15 ms or more.)
    pub(crate) fn flush(&mut self) {
        if let Some(encoder) = self.encoder.take() {
            self.belt.finish_and_recall_on_submit(&encoder);
            self.queue.submit([encoder.finish()]);
            // (lets the belt's finished buffers come back mapped)
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_are_reused_and_joined_again() {
        let mut list = FreeList::new(1024);
        let (a, b, c) = (list.take(256).unwrap(), list.take(256).unwrap(), list.take(512).unwrap());
        assert_eq!((a, b, c), (0, 256, 512));
        assert!(list.take(256).is_none(), "the page is full");
        list.give_back(b, 256);
        assert_eq!(list.take(256), Some(256), "a freed stretch is handed out again");
        list.give_back(a, 256);
        list.give_back(256, 256);
        list.give_back(c, 512);
        assert_eq!(list.free, vec![(0, 1024)], "neighbours join into one stretch");
        assert_eq!(list.take(1024), Some(0));
    }
}
