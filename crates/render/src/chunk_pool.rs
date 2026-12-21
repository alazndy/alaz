//! Threads that build chunk meshes and keep working between frames. A job carries a `ChunkSnapshot`, a copy of the chunk's
//! part of the world, so nothing here borrows the world the game changes every frame. The renderer hands in jobs at the
//! start of a frame and takes what is done at the end of it; a frame never waits for a worker (except the very first one,
//! which draws everything it shows).

use crate::land::ChunkSnapshot;
use crate::renderer::{build_chunk, RawChunk};
use crate::sprites::Art;
use std::collections::HashSet;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;

pub(crate) struct Job {
    pub key: (i32, i32),
    pub rect: (i32, i32, i32, i32),
    pub snap: ChunkSnapshot,
    pub with_terrain: bool,
    pub far: bool,
    pub art: Arc<Art>,
}

/// (epoch of the job, its chunk, the meshes; None if the worker panicked)
type Done = (u64, (i32, i32), Option<RawChunk>);

pub(crate) struct ChunkPool {
    jobs: Option<mpsc::Sender<(u64, Job)>>,
    done: mpsc::Receiver<Done>,
    threads: Vec<JoinHandle<()>>,
    /// Chunks handed in and not yet taken back.
    pending: HashSet<(i32, i32)>,
    /// Bumped by `reset`: what a worker finishes for an older epoch belongs to a world that is gone.
    epoch: u64,
}

impl ChunkPool {
    pub(crate) fn new() -> ChunkPool {
        let (jobs, job_rx) = mpsc::channel::<(u64, Job)>();
        let (done_tx, done) = mpsc::channel::<Done>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        // one core is left to the game itself; a chunk takes about half a millisecond, so a few threads are plenty
        let n = std::env::var("ALAZ_CHUNK_THREADS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|&n| n >= 1).unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 3));
        let threads = (0..n)
            .map(|i| {
                let (rx, tx) = (Arc::clone(&job_rx), done_tx.clone());
                std::thread::Builder::new()
                    .name(format!("chunk-{i}"))
                    .spawn(move || loop {
                        let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok((epoch, j)) = next else { return };
                        let key = j.key;
                        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build_chunk(&j.art, &j.snap, j.rect, j.key, j.with_terrain, j.far)));
                        if built.is_err() {
                            eprintln!("[chunk] building {key:?} panicked");
                        }
                        if tx.send((epoch, key, built.ok())).is_err() {
                            return;
                        }
                    })
                    .expect("spawn chunk worker")
            })
            .collect();
        ChunkPool { jobs: Some(jobs), done, threads, pending: HashSet::new(), epoch: 0 }
    }

    pub(crate) fn is_pending(&self, key: &(i32, i32)) -> bool {
        self.pending.contains(key)
    }

    pub(crate) fn pending(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn submit(&mut self, job: Job) {
        if self.pending.insert(job.key) {
            let _ = self.jobs.as_ref().expect("pool is alive").send((self.epoch, job));
        }
    }

    fn accept(&mut self, (epoch, key, raw): Done) -> Option<RawChunk> {
        if epoch != self.epoch {
            return None;
        }
        self.pending.remove(&key);
        raw
    }

    /// A finished chunk, if one is waiting.
    pub(crate) fn try_take(&mut self) -> Option<RawChunk> {
        while let Ok(d) = self.done.try_recv() {
            if let Some(raw) = self.accept(d) {
                return Some(raw);
            }
        }
        None
    }

    /// Waits for every chunk handed in so far.
    pub(crate) fn wait_all(&mut self) -> Vec<RawChunk> {
        let mut out = Vec::new();
        while !self.pending.is_empty() {
            match self.done.recv() {
                Ok(d) => out.extend(self.accept(d)),
                Err(_) => break,
            }
        }
        out
    }

    /// The world was replaced: forget what is in flight.
    pub(crate) fn reset(&mut self) {
        self.epoch += 1;
        self.pending.clear();
    }
}

impl Drop for ChunkPool {
    fn drop(&mut self) {
        self.jobs = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
