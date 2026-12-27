use crate::lang::tr;
use super::{Cell, PREVIEW, Res, Row, RowKey};
use aes::Aes256;
use aes::cipher::{Block, BlockCipherEncrypt, KeyInit};
use rusqlite::types::{Value, ValueRef};
use std::fs::File;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

#[cfg(windows)]
fn read_at(f: &File, b: &mut [u8], o: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, b, o)
}
#[cfg(windows)]
fn write_at(f: &File, b: &[u8], o: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_write(f, b, o)
}
#[cfg(unix)]
fn read_at(f: &File, b: &mut [u8], o: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, b, o)
}
#[cfg(unix)]
fn write_at(f: &File, b: &[u8], o: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(f, b, o)
}
fn read_exact_at(f: &File, mut b: &mut [u8], mut o: u64) -> io::Result<()> {
    while !b.is_empty() {
        match read_at(f, b, o)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => {
                o += n as u64;
                b = &mut b[n..];
            }
        }
    }
    Ok(())
}
fn write_all_at(f: &File, mut b: &[u8], mut o: u64) -> io::Result<()> {
    while !b.is_empty() {
        let n = write_at(f, b, o)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        o += n as u64;
        b = &b[n..];
    }
    Ok(())
}

pub static SECRET: AtomicBool = AtomicBool::new(false);
pub struct Scratch {
    file: File,
    key: Option<Box<Aes256>>,
}
impl Scratch {
    pub fn new() -> io::Result<Scratch> {
        let key = if SECRET.load(SeqCst) {
            let mut k = [0u8; 32];
            getrandom::fill(&mut k).map_err(|e| io::Error::other(e.to_string()))?;
            Some(Box::new(Aes256::new(&k.into())))
        } else {
            None
        };
        Ok(Scratch { file: tempfile::tempfile()?, key })
    }
    fn mask(k: &Aes256, b: &mut [u8], at: u64) {
        let mut pads = [Block::<Aes256>::default(); 64];
        let (mut i, mut n) = (0, at / 16);
        let mut skip = (at % 16) as usize;
        while i < b.len() {
            for p in &mut pads {
                p.fill(0);
                p[..8].copy_from_slice(&n.to_le_bytes());
                n += 1;
            }
            k.encrypt_blocks(&mut pads);
            for x in pads.iter().flat_map(|p| p.iter()).skip(skip) {
                let Some(y) = b.get_mut(i) else { return };
                *y ^= x;
                i += 1;
            }
            skip = 0;
        }
    }
    pub fn read(&self, b: &mut [u8], at: u64) -> io::Result<()> {
        read_exact_at(&self.file, b, at)?;
        if let Some(k) = &self.key {
            Self::mask(k, b, at);
        }
        Ok(())
    }
    pub fn write(&self, b: &[u8], at: u64) -> io::Result<()> {
        match &self.key {
            None => write_all_at(&self.file, b, at),
            Some(k) => {
                let mut v = b.to_vec();
                Self::mask(k, &mut v, at);
                write_all_at(&self.file, &v, at)
            }
        }
    }
}

const CHUNK: usize = 1 << 16;
const MEM_CHUNKS: usize = 32;

#[derive(Default)]
struct Inner {
    mem: Vec<Box<[i64]>>,
    file: Option<Scratch>,
    disk_chunks: u64,
    tail: Vec<i64>,
}
#[derive(Default)]
pub struct I64List {
    inner: Mutex<Inner>,
    len: AtomicU64,
}
impl I64List {
    pub fn len(&self) -> u64 {
        self.len.load(SeqCst)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn push_all(&self, mut v: &[i64]) -> io::Result<()> {
        let mut g = self.inner.lock().unwrap();
        while !v.is_empty() {
            let n = v.len().min(CHUNK - g.tail.len());
            g.tail.extend_from_slice(&v[..n]);
            v = &v[n..];
            if g.tail.len() == CHUNK {
                let full = std::mem::replace(&mut g.tail, Vec::with_capacity(CHUNK));
                if g.mem.len() < MEM_CHUNKS {
                    g.mem.push(full.into_boxed_slice());
                } else {
                    if g.file.is_none() {
                        g.file = Some(Scratch::new()?);
                    }
                    let bytes: Vec<u8> = full.iter().flat_map(|x| x.to_le_bytes()).collect();
                    g.file.as_ref().unwrap().write(&bytes, g.disk_chunks * (CHUNK as u64 * 8))?;
                    g.disk_chunks += 1;
                }
            }
            self.len.fetch_add(n as u64, SeqCst);
        }
        Ok(())
    }
    pub fn range(&self, start: u64, n: usize) -> io::Result<Vec<i64>> {
        let end = (start + n as u64).min(self.len());
        let mut out = Vec::with_capacity(n);
        let g = self.inner.lock().unwrap();
        let mut i = start;
        while i < end {
            let (c, off) = ((i / CHUNK as u64) as usize, (i % CHUNK as u64) as usize);
            let take = (CHUNK - off).min((end - i) as usize);
            if let Some(m) = g.mem.get(c) {
                out.extend_from_slice(&m[off..off + take]);
            } else if (c - g.mem.len()) < g.disk_chunks as usize {
                let mut b = vec![0u8; take * 8];
                g.file.as_ref().unwrap().read(&mut b, (c - g.mem.len()) as u64 * CHUNK as u64 * 8 + off as u64 * 8)?;
                out.extend(b.chunks_exact(8).map(|x| i64::from_le_bytes(x.try_into().unwrap())));
            } else {
                out.extend_from_slice(&g.tail[off..off + take]);
            }
            i += take as u64;
        }
        Ok(out)
    }
}

pub struct Spool {
    pub columns: Vec<String>,
    file: Scratch,
    offsets: I64List,
    rows: AtomicU64,
    bytes: AtomicU64,
    pub complete: AtomicBool,
    pub truncated: AtomicBool,
}
const FLUSH: usize = 1 << 20;

impl Spool {
    pub fn new(columns: Vec<String>) -> Res<Spool> {
        Ok(Spool {
            columns,
            file: Scratch::new()?,
            offsets: Default::default(),
            rows: 0.into(),
            bytes: 0.into(),
            complete: false.into(),
            truncated: false.into(),
        })
    }
    pub fn len(&self) -> u64 {
        self.rows.load(SeqCst)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn bytes(&self) -> u64 {
        self.bytes.load(SeqCst)
    }
    pub fn store(&self, part: &Part) -> Res<u64> {
        let at = self.bytes.fetch_add(part.buf.len() as u64, SeqCst);
        self.file.write(&part.buf, at)?;
        Ok(at)
    }
    pub fn append(&self, at: u64, offs: &[u32], keep: usize) -> Res<()> {
        let v: Vec<i64> = offs[..keep.min(offs.len())].iter().map(|o| (at + u64::from(*o)) as i64).collect();
        self.offsets.push_all(&v)?;
        self.rows.store(self.offsets.len(), SeqCst);
        Ok(())
    }
    pub fn writer(&self) -> SpoolWriter<'_> {
        SpoolWriter { s: self, buf: Vec::with_capacity(FLUSH + 4096), offs: vec![], pos: self.bytes(), last: std::time::Instant::now() }
    }
    fn header(&self, i: u64) -> Res<(Vec<u8>, u64)> {
        let off = *self.offsets.range(i, 1)?.first().ok_or(tr("Ligne hors limites"))? as u64;
        let mut h = vec![0u8; self.columns.len() * 9];
        self.file.read(&mut h, off)?;
        let data = off + h.len() as u64;
        Ok((h, data))
    }
    pub fn rows(&self, start: u64, n: usize) -> Res<Vec<Row>> {
        let end = (start + n as u64).min(self.len());
        (start..end)
            .map(|i| {
                let (h, mut pos) = self.header(i)?;
                let mut cells = Vec::with_capacity(self.columns.len());
                for c in h.chunks_exact(9) {
                    let x = u64::from_le_bytes(c[1..9].try_into().unwrap());
                    cells.push(match c[0] {
                        0 => Cell::Null,
                        1 => Cell::Int(x as i64),
                        2 => Cell::Real(f64::from_bits(x)),
                        t => {
                            let big = x as usize > super::CELL_INLINE;
                            let mut b = vec![0u8; if big { PREVIEW } else { x as usize }];
                            self.file.read(&mut b, pos)?;
                            pos += x;
                            match (t, big) {
                                (3, false) => Cell::from_ref(ValueRef::Text(&b)),
                                (4, false) => Cell::Blob(b),
                                _ => Cell::Big { text: t == 3, len: x, preview: b },
                            }
                        }
                    });
                }
                Ok(Row { key: RowKey::None, cells })
            })
            .collect()
    }
    pub fn full_row(&self, i: u64) -> Res<Vec<Value>> {
        let (h, mut pos) = self.header(i)?;
        h.chunks_exact(9)
            .map(|c| {
                let x = u64::from_le_bytes(c[1..9].try_into().unwrap());
                Ok(match c[0] {
                    0 => Value::Null,
                    1 => Value::Integer(x as i64),
                    2 => Value::Real(f64::from_bits(x)),
                    t => {
                        let mut b = vec![0u8; x as usize];
                        self.file.read(&mut b, pos)?;
                        pos += x;
                        if t == 3 { Value::Text(String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into())) } else { Value::Blob(b) }
                    }
                })
            })
            .collect()
    }
}

#[derive(Default)]
pub struct Part {
    pub buf: Vec<u8>,
    pub offs: Vec<u32>,
}
impl Part {
    pub fn push(&mut self, st: &rusqlite::Row<'_>, n: usize) -> Res<()> {
        self.offs.push(self.buf.len() as u32);
        let head = self.buf.len();
        self.buf.resize(head + n * 9, 0);
        for i in 0..n {
            let (t, x) = match st.get_ref(i)? {
                ValueRef::Null => (0u8, 0u64),
                ValueRef::Integer(i) => (1, i as u64),
                ValueRef::Real(f) => (2, f.to_bits()),
                ValueRef::Text(b) => {
                    self.buf.extend_from_slice(b);
                    (3, b.len() as u64)
                }
                ValueRef::Blob(b) => {
                    self.buf.extend_from_slice(b);
                    (4, b.len() as u64)
                }
            };
            let h = &mut self.buf[head + i * 9..][..9];
            h[0] = t;
            h[1..].copy_from_slice(&x.to_le_bytes());
        }
        Ok(())
    }
}

pub struct SpoolWriter<'a> {
    s: &'a Spool,
    buf: Vec<u8>,
    offs: Vec<i64>,
    pos: u64,
    last: std::time::Instant,
}
impl SpoolWriter<'_> {
    pub fn push(&mut self, row: &[ValueRef<'_>]) -> Res<()> {
        debug_assert_eq!(row.len(), self.s.columns.len());
        self.offs.push((self.pos + self.buf.len() as u64) as i64);
        for v in row {
            let (t, x) = match v {
                ValueRef::Null => (0u8, 0u64),
                ValueRef::Integer(i) => (1, *i as u64),
                ValueRef::Real(f) => (2, f.to_bits()),
                ValueRef::Text(b) => (3, b.len() as u64),
                ValueRef::Blob(b) => (4, b.len() as u64),
            };
            self.buf.push(t);
            self.buf.extend_from_slice(&x.to_le_bytes());
        }
        for v in row {
            if let ValueRef::Text(b) | ValueRef::Blob(b) = v {
                self.buf.extend_from_slice(b);
            }
        }
        if self.buf.len() >= FLUSH || self.offs.len() == 256 && self.last.elapsed().as_millis() > 60 || self.offs.len() >= 4096 {
            self.flush()?;
        }
        Ok(())
    }
    pub fn flush(&mut self) -> Res<()> {
        self.s.file.write(&self.buf, self.pos)?;
        self.pos += self.buf.len() as u64;
        self.buf.clear();
        self.s.offsets.push_all(&self.offs)?;
        self.offs.clear();
        self.s.bytes.store(self.pos, SeqCst);
        self.s.rows.store(self.s.offsets.len(), SeqCst);
        if self.last.elapsed().as_millis() > 60 {
            self.last = std::time::Instant::now();
            super::engine::wake();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brouillon_chiffre() {
        let s = Scratch { file: tempfile::tempfile().unwrap(), key: Some(Box::new(Aes256::new(&[7u8; 32].into()))) };
        let clair: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let mut at = 3;
        for m in clair.chunks(777) {
            s.write(m, at).unwrap();
            at += m.len() as u64;
        }
        for (from, n) in [(0usize, 5000usize), (1, 15), (13, 1), (1000, 1025), (4990, 10)] {
            let mut b = vec![0; n];
            s.read(&mut b, 3 + from as u64).unwrap();
            assert_eq!(b, clair[from..from + n]);
        }
        let mut brut = vec![0; 5000];
        read_exact_at(&s.file, &mut brut, 3).unwrap();
        assert!(brut.iter().zip(&clair).filter(|(a, b)| a == b).count() < 100);
    }
}
