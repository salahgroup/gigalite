use super::engine::{Ctx, Pool};
use super::schema::{Kind, Table};
use super::spool::{I64List, Scratch};
use super::view::{bounds, ordered, segments};
use super::{Res, qid};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;

const MIN_SPAN: i128 = 100_000;
const BUCKET: usize = 3 << 20;
const FILES: usize = 12;
const SHORT: usize = 16;
const TASK: u64 = 250_000;
const LONG: usize = 256;
const LIMIT: usize = 32_000;
const SAMPLES: usize = 16;
const CUT: u16 = 1 << 15;

fn encode(v: ValueRef<'_>, desc: bool, out: &mut Vec<u8>) {
    let start = out.len();
    let mut number = |f: f64, rest: i64| {
        let b = (if f == 0.0 { 0.0 } else { f }).to_bits();
        out.push(1);
        out.extend_from_slice(&(if b >> 63 == 1 { !b } else { b | 1 << 63 }).to_be_bytes());
        if f.abs() >= 9_007_199_254_740_992.0 {
            out.extend_from_slice(&((rest + 0x8000) as u16).to_be_bytes());
        }
    };
    match v {
        ValueRef::Null => out.push(0),
        ValueRef::Integer(i) => {
            let f = i as f64;
            number(f, (i as i128 - f as i128) as i64);
        }
        ValueRef::Real(f) => number(f, 0),
        ValueRef::Text(b) | ValueRef::Blob(b) => {
            out.push(if matches!(v, ValueRef::Text(_)) { 2 } else { 3 });
            for &x in b {
                if x < 2 {
                    out.push(1);
                }
                out.push(if x < 2 { x + 1 } else { x });
            }
            out.push(0);
        }
    }
    if desc {
        out[start..].iter_mut().for_each(|b| *b = !*b);
    }
}
fn encode_row(r: &rusqlite::Row<'_>, sort: &[(usize, bool)], out: &mut Vec<u8>) -> Res<bool> {
    out.clear();
    for (i, s) in sort.iter().enumerate() {
        let v = r.get_ref(i + 1)?;
        if let ValueRef::Text(b) | ValueRef::Blob(b) = v {
            if b.len() > LIMIT / 2 {
                return Ok(false);
            }
        }
        encode(v, s.1, out);
    }
    Ok(out.len() <= LIMIT)
}
fn head(k: &[u8], skip: usize) -> u64 {
    let k = k.get(skip..).unwrap_or_default();
    let mut b = [0u8; 8];
    let n = k.len().min(8);
    b[..n].copy_from_slice(&k[..n]);
    u64::from_be_bytes(b)
}
fn shared(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

struct Cuts {
    keys: Vec<Vec<u8>>,
    heads: Vec<u64>,
    skip: usize,
    same: Vec<bool>,
    known: Vec<usize>,
    keep: usize,
}
impl Cuts {
    fn new(mut v: Vec<Vec<u8>>, n: usize) -> Cuts {
        v.sort_unstable();
        let sampled = v.len();
        let picks: Vec<Vec<u8>> = if v.is_empty() { vec![] } else { (1..n).map(|i| v[i * v.len() / n].clone()).collect() };
        let (mut keys, mut same) = (Vec::<Vec<u8>>::new(), Vec::<bool>::new());
        for k in picks {
            if keys.last() == Some(&k) {
                *same.last_mut().unwrap() = true;
            } else {
                keys.push(k);
                same.push(false);
            }
        }
        let skip = match (keys.first(), keys.last()) {
            (Some(a), Some(b)) => shared(a, b),
            _ => 0,
        };
        let known = (0..=keys.len()).map(|i| if i == 0 || i == keys.len() { 0 } else { shared(&keys[i - 1], &keys[i]) }).collect();
        let mut cuts = Cuts { heads: keys.iter().map(|k| head(k, skip)).collect(), keys, skip, same, known, keep: usize::MAX };
        let ties = v.windows(2).filter(|w| cuts.find(&w[1]) % 2 == 0 && shared(&w[0], &w[1]) >= cuts.known[cuts.find(&w[1]) / 2] + SHORT && w[1].len() > cuts.known[cuts.find(&w[1]) / 2] + SHORT).count();
        if ties * 200 <= sampled {
            cuts.keep = SHORT;
        }
        cuts
    }
    fn len(&self) -> usize {
        self.keys.len() * 2 + 1
    }
    fn find(&self, k: &[u8]) -> usize {
        let Some(first) = self.keys.first() else { return 0 };
        if self.skip > 0 {
            let n = self.skip.min(k.len());
            match k[..n].cmp(&first[..self.skip]) {
                std::cmp::Ordering::Less => return 0,
                std::cmp::Ordering::Greater => return self.keys.len() * 2,
                _ => {}
            }
        }
        let h = head(k, self.skip);
        let mut p = self.heads.partition_point(|x| *x < h);
        while p < self.keys.len() && self.heads[p] == h {
            match self.keys[p].as_slice().cmp(k) {
                std::cmp::Ordering::Less => p += 1,
                std::cmp::Ordering::Equal if self.same[p] => return p * 2 + 1,
                _ => break,
            }
        }
        p * 2
    }
}

struct Piece {
    at: u64,
    len: u32,
    rows: u32,
}
struct Task {
    bucket: usize,
    from: usize,
    to: usize,
}

fn worth(c: &Connection, sql: &str) -> bool {
    let plan = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).and_then(|mut q| q.query_map([], |r| r.get::<_, String>(3))?.collect::<Result<Vec<_>, _>>());
    plan.is_ok_and(|p| {
        let has = |w: &str| p.iter().any(|d| d.contains(w));
        has("SCAN") && !has("SEARCH") && (has("TEMP B-TREE") || !has(" USING "))
    })
}

#[allow(clippy::too_many_arguments)]
pub fn sort(c: &Connection, ctx: &Ctx, pool: &Pool, t: &Table, sort: &[(usize, bool)], filter: &str, sql: &str, list: &I64List) -> Res<bool> {
    let sort: Vec<(usize, bool)> = sort.iter().copied().filter(|s| s.0 < t.columns.len()).collect();
    if sort.is_empty() || t.kind == Kind::Virtual || !worth(c, sql) {
        return Ok(false);
    }
    if c.query_row("PRAGMA encoding", [], |r| r.get::<_, String>(0))? != "UTF-8" {
        return Ok(false);
    }
    for s in &sort {
        match c.column_metadata(Some(t.db.as_str()), t.name.as_str(), t.columns[s.0].name.as_str()) {
            Ok((_, Some(x), ..)) if x.to_bytes().eq_ignore_ascii_case(b"BINARY") => {}
            _ => return Ok(false),
        }
    }
    let Some((min, max)) = bounds(c, t)? else { return Ok(true) };
    let span = max as i128 - min as i128 + 1;
    if span < MIN_SPAN {
        return Ok(false);
    }
    let r = t.rowid.unwrap();
    let full = t.full_name();
    let cols = sort.iter().map(|s| qid(&t.columns[s.0].name)).collect::<Vec<_>>().join(",");
    let guess = (span / 100_000).clamp(8, 512) as usize;
    let count = guess * SAMPLES;
    let batch = count.div_ceil(48);
    let pick = format!("SELECT {r},{cols} FROM {full} NOT INDEXED WHERE {r}>=?1 ORDER BY {r} LIMIT 1");
    let mut sample: Vec<Vec<u8>> = Vec::with_capacity(count);
    let short = AtomicBool::new(true);
    ordered(
        c,
        ctx,
        Some(pool),
        48,
        |c, i| {
            let mut q = c.prepare_cached(&pick)?;
            let mut out = Vec::with_capacity(batch);
            for k in i * batch..(i + 1) * batch {
                let at = (min as i128 + span * k as i128 / (batch * 48) as i128) as i64;
                let mut rows = q.query([at])?;
                if let Some(x) = rows.next()? {
                    let mut b = vec![];
                    if !encode_row(x, &sort, &mut b)? {
                        short.store(false, SeqCst);
                    }
                    out.push(b);
                }
            }
            Ok(out)
        },
        |mut v| {
            sample.append(&mut v);
            Ok(())
        },
    )?;
    let mean = sample.iter().map(Vec::len).sum::<usize>() / sample.len().max(1);
    if !short.load(SeqCst) || mean > LONG {
        return Ok(false);
    }
    let n = ((span * (mean.min(SHORT + 4) + 10) as i128) / BUCKET as i128).clamp(16, 1024) as usize;
    let cuts = Cuts::new(sample, n);
    let (parts, seg) = segments(min, max);
    let files = (0..FILES).map(|_| Ok((Scratch::new()?, AtomicU64::new(0)))).collect::<Res<Vec<_>>>()?;
    let spare: Mutex<Vec<Vec<(Vec<u8>, u32)>>> = Default::default();
    let mut index: Vec<Vec<Piece>> = Vec::with_capacity(parts);
    let w = if filter.is_empty() { String::new() } else { format!(" AND ({filter})") };
    let scan = format!("SELECT {r},{cols} FROM {full} NOT INDEXED WHERE {r} BETWEEN ?1 AND ?2{w} ORDER BY {r}");
    ordered(
        c,
        ctx,
        Some(pool),
        parts,
        |c, i| {
            if !short.load(SeqCst) {
                return Ok(vec![]);
            }
            let (lo, hi) = seg(i);
            let mut q = c.prepare_cached(&scan)?;
            let mut rows = q.query([lo, hi])?;
            let mut bins = spare.lock().unwrap().pop().unwrap_or_else(|| (0..cuts.len()).map(|_| (vec![], 0)).collect());
            let mut key = Vec::with_capacity(64);
            while let Some(x) = rows.next()? {
                let id: i64 = x.get(0)?;
                if !encode_row(x, &sort, &mut key)? {
                    short.store(false, SeqCst);
                    return Ok(vec![]);
                }
                let k = cuts.find(&key);
                let b = &mut bins[k];
                if k % 2 == 0 {
                    let rest = &key[cuts.known[k / 2]..];
                    let cut = rest.len() > cuts.keep;
                    let rest = &rest[..rest.len().min(cuts.keep)];
                    b.0.extend_from_slice(&(rest.len() as u16 | if cut { CUT } else { 0 }).to_le_bytes());
                    b.0.extend_from_slice(rest);
                }
                b.0.extend_from_slice(&id.to_le_bytes());
                b.1 += 1;
            }
            let total: usize = bins.iter().map(|b| b.0.len()).sum();
            let (file, size) = &files[i % FILES];
            let start = size.fetch_add(total as u64, SeqCst);
            let mut all = Vec::with_capacity(total);
            let pieces = bins
                .iter_mut()
                .map(|b| {
                    let p = Piece { at: start + all.len() as u64, len: b.0.len() as u32, rows: b.1 };
                    all.extend_from_slice(&b.0);
                    b.0.clear();
                    b.1 = 0;
                    p
                })
                .collect::<Vec<_>>();
            file.write(&all, start)?;
            spare.lock().unwrap().push(bins);
            Ok(pieces)
        },
        |p| {
            index.push(p);
            Ok(())
        },
    )?;
    if !short.load(SeqCst) {
        return Ok(false);
    }
    drop(spare);
    let back = sort.last().unwrap().1;
    let mut tasks = vec![];
    for b in 0..cuts.len() {
        if b % 2 == 0 {
            if index.iter().any(|p| p[b].rows > 0) {
                tasks.push(Task { bucket: b, from: 0, to: parts });
            }
            continue;
        }
        let (mut from, mut rows) = (0, 0u64);
        let first = tasks.len();
        for i in 0..parts {
            rows += u64::from(index[i][b].rows);
            if rows >= TASK || i + 1 == parts && rows > 0 {
                tasks.push(Task { bucket: b, from, to: i + 1 });
                (from, rows) = (i + 1, 0);
            }
        }
        if back {
            tasks[first..].reverse();
        }
    }
    let one = format!("SELECT {r},{cols} FROM {full} WHERE {r}=?1");
    let mut last = std::time::Instant::now();
    ordered(
        c,
        ctx,
        Some(pool),
        tasks.len(),
        |c, i| {
            let Task { bucket, from, to } = tasks[i];
            let mut places = vec![];
            let (mut at, mut rows) = (0, 0);
            for (j, p) in index[from..to].iter().enumerate() {
                let p = &p[bucket];
                places.push((from + j, at, p));
                at += p.len as usize;
                rows += p.rows as usize;
            }
            let mut data = vec![0u8; at];
            for f in 0..FILES {
                let f = (f + i) % FILES;
                for (_, at, p) in places.iter().filter(|(j, _, p)| j % FILES == f && p.len > 0) {
                    files[f].0.read(&mut data[*at..at + p.len as usize], p.at)?;
                }
            }
            if bucket % 2 == 1 {
                let mut v: Vec<i64> = data.chunks_exact(8).map(|x| i64::from_le_bytes(x.try_into().unwrap())).collect();
                if back {
                    v.reverse();
                }
                return Ok(v);
            }
            let (mut v, runs) = sort_bucket(&data, rows, back);
            drop(data);
            if !runs.is_empty() {
                let mut q = c.prepare_cached(&one)?;
                for (from, to) in runs {
                    let mut full = Vec::with_capacity(to - from);
                    for &id in &v[from..to] {
                        let mut k = vec![];
                        if let Some(x) = q.query([id])?.next()? {
                            encode_row(x, &sort, &mut k)?;
                        }
                        full.push((k, id));
                    }
                    ctx.check()?;
                    full.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| if back { b.1.cmp(&a.1) } else { a.1.cmp(&b.1) }));
                    v[from..to].iter_mut().zip(full).for_each(|(x, y)| *x = y.1);
                }
            }
            Ok(v)
        },
        |v: Vec<i64>| {
            list.push_all(&v)?;
            if last.elapsed().as_millis() > 150 {
                last = std::time::Instant::now();
                super::engine::wake();
            }
            Ok(())
        },
    )?;
    Ok(true)
}

fn sort_bucket(data: &[u8], rows: usize, back: bool) -> (Vec<i64>, Vec<(usize, usize)>) {
    let mark = |at: usize| u16::from_le_bytes(data[at..at + 2].try_into().unwrap());
    let key = |at: u32| &data[at as usize + 2..at as usize + 2 + (mark(at as usize) & !CUT) as usize];
    let mut v: Vec<(u64, u32)> = Vec::with_capacity(rows);
    let mut at = 0;
    while at < data.len() {
        let k = key(at as u32);
        v.push((head(k, 0), at as u32));
        at += k.len() + 10;
    }
    v.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| key(a.1).cmp(key(b.1))).then_with(|| if back { b.1.cmp(&a.1) } else { a.1.cmp(&b.1) })
    });
    let mut runs = vec![];
    let mut i = 0;
    while i < v.len() {
        let mut j = i + 1;
        if mark(v[i].1 as usize) & CUT != 0 {
            while j < v.len() && v[j].0 == v[i].0 && key(v[j].1) == key(v[i].1) {
                j += 1;
            }
            if j > i + 1 {
                runs.push((i, j));
            }
        }
        i = j;
    }
    let ids = v
        .into_iter()
        .map(|(_, s)| {
            let e = s as usize + 2 + key(s).len();
            i64::from_le_bytes(data[e..e + 8].try_into().unwrap())
        })
        .collect();
    (ids, runs)
}
