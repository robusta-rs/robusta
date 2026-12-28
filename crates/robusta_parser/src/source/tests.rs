#[cfg(target_pointer_width = "64")]
use std::ptr::NonNull;
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process, slice, str,
};

use robusta_allocator::Allocator;
#[cfg(target_pointer_width = "64")]
use robusta_syntax::node::NodeId;

use super::{Source, reader::READER_INITIAL_CAPACITY};

/// A file in the system's temp directory, which is deleted on drop.
struct TempFile(PathBuf);

impl TempFile {
    /// Create a temp file called `name`, containing `contents`.
    fn new(name: &str, contents: &[u8]) -> Self {
        let path = Self::path_for(name);
        fs::write(&path, contents).unwrap();
        Self(path)
    }

    /// Get path for a temp file called `name`. Does not create the file.
    fn path_for(name: &str) -> PathBuf {
        env::temp_dir().join(format!("robusta_parser_source_{}_{name}", process::id()))
    }

    /// Get path of this temp file.
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    /// Delete the temp file.
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Get `len` bytes of text.
///
/// Built by repeating a string. Collecting it from an iterator, 1 byte at a time,
/// is very slow under Miri.
fn text_of_len(len: usize) -> Vec<u8> {
    const UNIT: &[u8] = b"abcdefg\n";
    let mut bytes = UNIT.repeat(len.div_ceil(UNIT.len()));
    bytes.truncate(len);
    bytes
}

/// Byte strings to create `Source`s from.
/// Lengths are around the sizes which `Read::read_to_end` treats specially.
/// Some are not valid UTF-8.
fn inputs() -> Vec<Vec<u8>> {
    let mut inputs: Vec<Vec<u8>> = [&b""[..], b"x", b"int x = 1;", "日本語".as_bytes(), b"a\0b"]
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
    for len in [31, 32, 33, 63, 64, 65, 8191, 8192, 8193, 100_000] {
        inputs.push(text_of_len(len));
    }
    inputs.push(b"char x = '\xFF';".to_vec());
    inputs
}

/// Assert that `source` contains `bytes`, aligned on `Source::ALIGNMENT` and followed by
/// `Source::PADDING` zero bytes.
fn assert_source(source: &Source<'_>, bytes: &[u8], is_valid_utf8: bool) {
    assert_eq!(source.as_bytes(), bytes);
    assert_eq!(source.is_valid_utf8, is_valid_utf8);
    assert!(source.ptr.addr().get().is_multiple_of(Source::ALIGNMENT));

    // SAFETY: Source bytes are followed by `PADDING` initialized bytes
    let padding = unsafe {
        let padding_ptr = source.ptr.add(source.len);
        slice::from_raw_parts(padding_ptr.as_ptr(), Source::PADDING)
    };
    assert!(padding.iter().all(|&byte| byte == 0));
}

#[test]
fn from_str() {
    let allocator = Allocator::default();
    for text in ["", "x", "int x = 1;", "日本語", "a\0b"] {
        let source = Source::from_str(text, &allocator);
        assert_source(&source, text.as_bytes(), true);
        // Source is copied
        assert_ne!(source.as_bytes().as_ptr(), text.as_ptr());
    }
}

#[test]
fn from_strs() {
    let allocator = Allocator::default();
    assert_source(&Source::from_strs([], &allocator), b"", true);
    let source = Source::from_strs(["class A {\n", "int x;", "\n}"], &allocator);
    assert_source(&source, b"class A {\nint x;\n}", true);
    let source = Source::from_strs(["", "日本", "", "語", ""], &allocator);
    assert_source(&source, "日本語".as_bytes(), true);
}

#[test]
fn read_from_file() {
    let allocator = Allocator::default();
    for (index, bytes) in inputs().iter().enumerate() {
        let file = TempFile::new(&format!("read_from_file_{index}.java"), bytes);
        let source = Source::read_from_file(file.path(), &allocator).unwrap();
        assert_source(&source, bytes, false);
    }
}

#[test]
fn read_from_file_errors() {
    let allocator = Allocator::default();
    let path = TempFile::path_for("does_not_exist.java");
    let err = Source::read_from_file(&path, &allocator).err().unwrap();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
}

/// Reader which yields `bytes`, at most `chunk_len` bytes per read.
struct ChunkedReader<'b> {
    bytes: &'b [u8],
    chunk_len: usize,
}

impl Read for ChunkedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(self.chunk_len).min(self.bytes.len());
        let (chunk, rest) = self.bytes.split_at(len);
        buf[..len].copy_from_slice(chunk);
        self.bytes = rest;
        Ok(len)
    }
}

/// Reader which yields `bytes`, and then fails.
struct FailingReader<'b> {
    bytes: &'b [u8],
}

impl Read for FailingReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.bytes.is_empty() {
            return Err(io::Error::other("Reader failed"));
        }
        self.bytes.read(buf)
    }
}

/// Byte strings to read with `Source::read_from_reader`.
///
/// [`inputs`], plus lengths around the sizes where:
/// - Buffer fills up, and has to grow to read more data.
/// - Buffer has no room left for the padding after the data, and has to grow to make room.
fn reader_inputs() -> Vec<Vec<u8>> {
    let mut inputs = inputs();
    for multiple in [1, 2, 4] {
        let capacity = READER_INITIAL_CAPACITY * multiple;
        for boundary in [capacity - Source::PADDING, capacity] {
            for len in [boundary - 1, boundary, boundary + 1] {
                inputs.push(text_of_len(len));
            }
        }
    }
    inputs
}

#[test]
fn read_from_reader() {
    // Max number of reads to read an input in.
    // Each read is slow under Miri, so long inputs are not read in small chunks.
    // Inputs of around `READER_INITIAL_CAPACITY` bytes are still read in chunks of 100 bytes,
    // so reading in many chunks is tested when the buffer has to grow.
    const MAX_READS: usize = 100;

    let allocator = Allocator::default();
    for bytes in reader_inputs() {
        for chunk_len in [1, 7, 100, 8192, usize::MAX] {
            if bytes.len() / chunk_len > MAX_READS {
                continue;
            }

            let reader = ChunkedReader { bytes: &bytes, chunk_len };
            let source = Source::read_from_reader(reader, &allocator).unwrap();
            assert_source(&source, &bytes, false);
        }
    }
}

/// The buffer grows in place, if the arena's current chunk has room.
/// No smaller buffers are left behind in the arena.
#[test]
fn read_from_reader_grows_in_place() {
    const LEN: usize = 100_000;
    let bytes = text_of_len(LEN);

    let mut allocator = Allocator::default();
    allocator.alloc_str(&" ".repeat(1024 * 1024));
    allocator.reset();
    let source = Source::read_from_reader(bytes.as_slice(), &allocator).unwrap();
    assert_source(&source, &bytes, false);

    // Arena contains only the buffer, which doubled in size until it was large enough.
    // Aligning the buffer may leave up to `ALIGNMENT - 1` unused bytes after it.
    let mut capacity = READER_INITIAL_CAPACITY;
    while capacity < LEN + Source::PADDING {
        capacity *= 2;
    }
    let used_bytes = allocator.used_bytes();
    assert!(used_bytes >= capacity && used_bytes < capacity + Source::ALIGNMENT);
}

#[test]
fn read_from_reader_errors() {
    let allocator = Allocator::default();
    for bytes in reader_inputs() {
        let err = Source::read_from_reader(FailingReader { bytes: &bytes }, &allocator);
        assert_eq!(err.err().unwrap().kind(), io::ErrorKind::Other);
    }
}

/// Same result as `str::from_utf8`, and validated on the 1st call only.
#[test]
fn as_str() {
    let allocator = Allocator::default();
    let invalid_ends =
        [&b"\x80"[..], b"\xC2", b"\xEF\xBB", b"\xC0\xAF", b"\xED\xA0\x80", b"\xF4\x90\x80\x80"]
            .map(|end| [&text_of_len(8191), end].concat());
    for bytes in inputs().into_iter().chain(invalid_ends) {
        let mut source = Source::read_from_reader(bytes.as_slice(), &allocator).unwrap();
        let expected = str::from_utf8(&bytes);
        assert_eq!(source.as_str(), expected);
        assert_eq!(source.is_valid_utf8, expected.is_ok());
        assert_eq!(source.as_str(), expected);
    }
}

#[test]
fn source_that_is_not_utf8_fails_to_parse() {
    let allocator = Allocator::default();
    let source = Source::read_from_reader(&b"class A {} // \xFF"[..], &allocator).unwrap();
    let ret = source.parse();
    assert!(ret.fatal_error);
    assert!(ret.unit.types().is_empty());
    assert_eq!(ret.diagnostics.len(), 1);
    assert_eq!(ret.diagnostics[0].message, "file appears to be binary");
}

// Skip on 32-bit systems: a source longer than `isize::MAX` cannot exist.
#[cfg(target_pointer_width = "64")]
#[test]
fn overlong_source_yields_a_fatal_empty_unit() {
    const LEN: usize = robusta_lexer::MAX_LEN + 1;

    // `vec![0; n]` allocates zeroed pages without writing 4 GiB, and the
    // length guard rejects the source before any byte is read.
    let mut bytes = vec![0u8; LEN + 2 * Source::PADDING];
    let offset = bytes.as_ptr().align_offset(Source::ALIGNMENT);
    let ptr = NonNull::from(&mut bytes[offset..]).cast::<u8>();
    let allocator = Allocator::new();
    // SAFETY: `ptr` is aligned on `ALIGNMENT`, and points to at least `LEN + PADDING`
    // initialized bytes. They outlive the `Source` as an arena's would, and nothing else uses them.
    let source = unsafe { Source::from_raw_parts(ptr, LEN, true, &allocator) };
    let ret = source.parse();
    assert!(ret.fatal_error);
    assert!(ret.unit.types().is_empty());
    assert_eq!(ret.unit.source_text, "");
    assert!(ret.unit.comments.is_empty());
    assert_eq!(ret.unit.node_id(), NodeId::ROOT);
    assert_ne!(ret.unit.content.node_id(), NodeId::ROOT);
    // The placeholder's lists stay empty without taking arena space.
    assert_eq!(allocator.used_bytes(), 0);
    assert_eq!(ret.diagnostics.len(), 1);
    assert_eq!(ret.diagnostics[0].message, "source length exceeds 4 GiB limit");
}
