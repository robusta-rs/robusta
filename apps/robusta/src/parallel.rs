use std::num::NonZeroUsize;
use std::sync::{OnceLock, mpsc};

use rayon::prelude::*;
use robusta_diagnostics::Output;

/// A destination for one file's streamed output. The process-wide [`Output`]
/// writes straight to stdio; a [`Buffer`] collects a worker's output so the
/// main thread can write results in input order. Both let the per-file work be
/// identical on the main thread (stdin) and on rayon workers.
pub trait Sink {
    /// Append to stdout without a trailing newline.
    fn stdout(&mut self, text: &str);
    /// Append one line to stdout.
    fn stdout_line(&mut self, line: &str);
    /// Append to stderr without a trailing newline. Per-file stderr is always a
    /// reporter's already-terminated diagnostic block, written in one go.
    fn stderr(&mut self, text: &str);
}

impl Sink for Output {
    fn stdout(&mut self, text: &str) {
        Output::stdout(self, text);
    }

    fn stdout_line(&mut self, line: &str) {
        Output::stdout_line(self, line);
    }

    fn stderr(&mut self, text: &str) {
        Output::stderr(self, text);
    }
}

/// One file's buffered stdout and stderr, written to the shared [`Output`] in
/// input order as [`for_each_file`] hands each result back.
#[derive(Default)]
pub struct Buffer {
    stdout: String,
    stderr: String,
}

impl Buffer {
    /// Emit this file's captured output to the shared streams. Called on the
    /// main thread in input order, so the byte stream matches a serial run.
    pub fn write_to(&self, out: &mut Output) {
        out.report(&self.stdout, &self.stderr);
    }
}

impl Sink for Buffer {
    fn stdout(&mut self, text: &str) {
        self.stdout.push_str(text);
    }

    fn stdout_line(&mut self, line: &str) {
        self.stdout.push_str(line);
        self.stdout.push('\n');
    }

    fn stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }
}

/// Initialize the one worker pool used by source discovery and per-file
/// processing.
///
/// This must run before either phase: discovery sizes its walker from the
/// pool, and a late initialization would let the first parallel iterator
/// choose a different count from `--threads`.
pub fn initialize(threads: Option<usize>) {
    static POOL: OnceLock<()> = OnceLock::new();
    POOL.get_or_init(|| {
        let count = resolve_thread_count(threads);
        rayon::ThreadPoolBuilder::new()
            .num_threads(count)
            .build_global()
            .expect("rayon was initialized before the CLI runtime options");
    });
}

/// The worker count shared by every parallel phase of the run.
pub fn thread_count() -> usize {
    rayon::current_num_threads()
}

/// Results a worker sends together. Each send can wake the receiving thread,
/// which costs more than a small file's processing.
const BATCH_SIZE: usize = 64;

/// Run `work` over `files` on the worker pool, and hand each file and its
/// result to `receive` on the calling thread in input order.
///
/// A result is received once it, every result before it, and the rest of its
/// worker's batch are ready, so the calling thread writes output while the
/// workers process later files, and the byte stream matches a serial run.
pub fn for_each_file<I, T, F, R>(files: &[I], work: F, mut receive: R)
where
    I: Sync,
    T: Send,
    F: Fn(&I) -> T + Sync + Send,
    R: FnMut(&I, T),
{
    // One file, such as standard input, has no later file to overlap its
    // output with, so it runs on the pool without a receiving thread.
    if let [file] = files {
        receive(file, rayon::scope(|_| work(file)));
        return;
    }
    let (sender, receiver) = mpsc::channel::<Vec<(usize, T)>>();
    std::thread::scope(|scope| {
        let workers = scope.spawn(|| {
            // The receiver only stops listening when `receive` panics.
            files
                .par_iter()
                .enumerate()
                .fold(Vec::new, |mut batch, (index, file)| {
                    batch.push((index, work(file)));
                    if batch.len() == BATCH_SIZE {
                        let _ = sender.send(std::mem::take(&mut batch));
                    }
                    batch
                })
                .for_each_with(sender.clone(), |sender, batch| {
                    let _ = sender.send(batch);
                });
            drop(sender);
        });
        let mut pending: Vec<Option<T>> =
            std::iter::repeat_with(|| None).take(files.len()).collect();
        let mut next = 0;
        for (index, result) in receiver.into_iter().flatten() {
            pending[index] = Some(result);
            while let Some(result) = pending.get_mut(next).and_then(Option::take) {
                receive(&files[next], result);
                next += 1;
            }
        }
        workers.join().unwrap_or_else(|payload| std::panic::resume_unwind(payload));
    });
}

/// Resolve the worker count: an explicit positive `--threads`, else the
/// available parallelism, else a single thread. `--threads 0` therefore means
/// the available parallelism too.
fn resolve_thread_count(threads: Option<usize>) -> usize {
    if let Some(count) = threads.filter(|&count| count > 0) {
        return count;
    }
    std::thread::available_parallelism().map_or(1, NonZeroUsize::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Later files finish first here, and are still received after every
    /// file before them.
    #[test]
    fn receives_results_in_input_order() {
        let files = (0..64_u64).collect::<Vec<_>>();
        let mut received = Vec::new();

        for_each_file(
            &files,
            |&file| {
                std::thread::sleep(std::time::Duration::from_micros(64 - file));
                file
            },
            |_, file| received.push(file),
        );

        assert_eq!(received, files);
    }

    #[test]
    fn resolves_explicit_thread_counts_and_zero_as_auto() {
        assert_eq!(resolve_thread_count(Some(8)), 8);
        assert_eq!(resolve_thread_count(Some(1)), 1);
        assert_eq!(resolve_thread_count(Some(0)), resolve_thread_count(None));
    }
}
