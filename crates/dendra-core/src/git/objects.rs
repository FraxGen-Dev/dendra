use std::io::Read;
use std::path::{Path, PathBuf};

const MOST: usize = 1024 * 1024;
const MOST_PLAIN: usize = 4 * 1024 * 1024;

pub struct Objects {
    dir: PathBuf,
}

impl Objects {
    pub(super) fn new(common: &Path) -> Objects {
        Objects {
            dir: common.join("objects"),
        }
    }

    pub fn read(&self, id: &str) -> Option<(String, Vec<u8>)> {
        if id.len() != 40 || !super::is_oid(id) {
            return None;
        }
        let packed = small(&self.dir.join(&id[..2]).join(&id[2..]), MOST)?;
        let whole = inflate(&packed, MOST + 64)?;
        if hex(&sha1(&[&whole])) != id {
            return None;
        }
        let end = whole.iter().position(|b| *b == 0)?;
        let (kind, size) = std::str::from_utf8(&whole[..end]).ok()?.split_once(' ')?;
        let body = &whole[end + 1..];
        (size.parse() == Ok(body.len())).then(|| (kind.to_string(), body.to_vec()))
    }

    pub fn tree_of(&self, commit: &str) -> Option<String> {
        let (kind, body) = self.read(commit)?;
        let line = body.split(|b| *b == b'\n').next()?;
        let id = std::str::from_utf8(line).ok()?.strip_prefix("tree ")?;
        (kind == "commit" && super::is_oid(id)).then(|| id.to_string())
    }

    pub fn tree(&self, id: &str) -> Option<Vec<(String, String, String)>> {
        let (kind, body) = self.read(id)?;
        if kind != "tree" {
            return None;
        }
        let mut out = Vec::new();
        let mut rest = body.as_slice();
        while !rest.is_empty() {
            let end = rest.iter().position(|b| *b == 0)?;
            let (mode, name) = std::str::from_utf8(&rest[..end]).ok()?.split_once(' ')?;
            let id = rest.get(end + 1..end + 21)?;
            out.push((mode.to_string(), name.to_string(), hex(id)));
            rest = &rest[end + 21..];
        }
        Some(out)
    }
}

pub fn same_file(path: &Path, id: &str) -> Option<Vec<u8>> {
    let is = |b: &[u8]| hex(&sha1(&[format!("blob {}\0", b.len()).as_bytes(), b])) == id;
    let bytes = small(path, MOST_PLAIN)?;
    if is(&bytes) {
        return Some(bytes);
    }
    if !bytes.windows(2).any(|w| w == b"\r\n") {
        return None;
    }
    let mut plain = Vec::with_capacity(bytes.len());
    for (i, b) in bytes.iter().enumerate() {
        if *b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
            plain.push(*b);
        }
    }
    is(&plain).then_some(plain)
}

fn small(path: &Path, most: usize) -> Option<Vec<u8>> {
    let mut how = std::fs::OpenOptions::new();
    how.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(
        &mut how,
        windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
    );
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut how, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let f = how.open(path).ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || crate::isolate::is_link(&m) || m.len() > most as u64 {
        return None;
    }
    let mut out = Vec::with_capacity(m.len() as usize + 1);
    f.take(most as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() <= most).then_some(out)
}

fn hex(b: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    b.iter()
        .flat_map(|b| [b >> 4, b & 15])
        .map(|n| char::from(DIGITS[usize::from(n)]))
        .collect()
}

fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut block = |b: &[u8; 64]| {
        let mut w = [0u32; 80];
        for (w, c) in w.iter_mut().zip(b.as_chunks::<4>().0) {
            *w = u32::from_be_bytes(*c);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5a827999),
                1 => (b ^ c ^ d, 0x6ed9eba1),
                2 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (h, x) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(x);
        }
    };
    let mut hold = [0u8; 64];
    let (mut n, mut total) = (0usize, 0u64);
    for part in parts {
        total += part.len() as u64;
        let mut p = *part;
        if n > 0 {
            let take = p.len().min(64 - n);
            hold[n..n + take].copy_from_slice(&p[..take]);
            (n, p) = (n + take, &p[take..]);
            if n < 64 {
                continue;
            }
            block(&hold);
        }
        let (whole, rest) = p.as_chunks::<64>();
        whole.iter().for_each(&mut block);
        hold[..rest.len()].copy_from_slice(rest);
        n = rest.len();
    }
    hold[n] = 0x80;
    hold[n + 1..].fill(0);
    if n >= 56 {
        block(&hold);
        hold.fill(0);
    }
    hold[56..].copy_from_slice(&(total * 8).to_be_bytes());
    block(&hold);
    let mut out = [0u8; 20];
    for (o, h) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *o = h.to_be_bytes();
    }
    out
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u32,
    n: u32,
}

impl Bits<'_> {
    fn take(&mut self, want: u32) -> Option<u32> {
        while self.n < want {
            self.hold |= u32::from(*self.data.get(self.at)?) << self.n;
            self.at += 1;
            self.n += 8;
        }
        let v = self.hold & ((1u32 << want) - 1);
        self.hold >>= want;
        self.n -= want;
        Some(v)
    }

    fn code(&mut self, t: &Codes) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for count in &t.count[1..] {
            code |= self.take(1)? as i32;
            let count = i32::from(*count);
            if code - count < first {
                return t.symbol.get((index + code - first) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

struct Codes {
    count: [u16; 16],
    symbol: Vec<usize>,
}

impl Codes {
    fn new(lengths: &[u8]) -> Codes {
        let mut count = [0u16; 16];
        for l in lengths {
            count[usize::from(*l)] += 1;
        }
        let mut symbol: Vec<usize> = (0..lengths.len()).filter(|i| lengths[*i] > 0).collect();
        symbol.sort_by_key(|i| lengths[*i]);
        count[0] = 0;
        Codes { count, symbol }
    }
}

fn inflate(data: &[u8], most: usize) -> Option<Vec<u8>> {
    const LEN: [(u16, u32); 29] = [
        (3, 0),
        (4, 0),
        (5, 0),
        (6, 0),
        (7, 0),
        (8, 0),
        (9, 0),
        (10, 0),
        (11, 1),
        (13, 1),
        (15, 1),
        (17, 1),
        (19, 2),
        (23, 2),
        (27, 2),
        (31, 2),
        (35, 3),
        (43, 3),
        (51, 3),
        (59, 3),
        (67, 4),
        (83, 4),
        (99, 4),
        (115, 4),
        (131, 5),
        (163, 5),
        (195, 5),
        (227, 5),
        (258, 0),
    ];
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let (head, flags) = (*data.first()?, *data.get(1)?);
    if head & 15 != 8
        || flags & 32 != 0
        || !(u16::from(head) << 8 | u16::from(flags)).is_multiple_of(31)
    {
        return None;
    }
    let mut b = Bits {
        data,
        at: 2,
        hold: 0,
        n: 0,
    };
    let mut out: Vec<u8> = Vec::with_capacity((data.len() * 3).min(most));
    loop {
        let last = b.take(1)? == 1;
        let (lit, dist) = match b.take(2)? {
            0 => {
                (b.hold, b.n) = (0, 0);
                let size = b.data.get(b.at..b.at + 4)?;
                let n = usize::from(u16::from_le_bytes([size[0], size[1]]));
                out.extend_from_slice(b.data.get(b.at + 4..b.at + 4 + n)?);
                b.at += 4 + n;
                if out.len() > most {
                    return None;
                }
                if last {
                    return Some(out);
                }
                continue;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                (Codes::new(&l), Codes::new(&[5; 30]))
            }
            2 => {
                let (lits, dists) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1);
                let mut l = [0u8; 19];
                for at in &ORDER[..b.take(4)? as usize + 4] {
                    l[*at] = b.take(3)? as u8;
                }
                let short = Codes::new(&l);
                let mut l: Vec<u8> = Vec::with_capacity(lits + dists);
                while l.len() < lits + dists {
                    let (v, n) = match b.code(&short)? {
                        16 => (*l.last()?, 3 + b.take(2)?),
                        17 => (0, 3 + b.take(3)?),
                        18 => (0, 11 + b.take(7)?),
                        v => (v as u8, 1),
                    };
                    l.extend(std::iter::repeat_n(v, n as usize));
                }
                if l.len() != lits + dists {
                    return None;
                }
                (Codes::new(&l[..lits]), Codes::new(&l[lits..]))
            }
            _ => return None,
        };
        loop {
            match b.code(&lit)? {
                256 => break,
                v @ 0..=255 => out.push(v as u8),
                v => {
                    let (base, more) = *LEN.get(v - 257)?;
                    let n = usize::from(base) + b.take(more)? as usize;
                    let d = b.code(&dist)?;
                    let far = match d {
                        0..=3 => d + 1,
                        4..=29 => {
                            let more = (d / 2 - 1) as u32;
                            ((2 + d % 2) << more) + b.take(more)? as usize + 1
                        }
                        _ => return None,
                    };
                    let from = out.len().checked_sub(far)?;
                    for i in from..from + n {
                        out.push(out[i]);
                    }
                }
            }
            if out.len() > most {
                return None;
            }
        }
        if last {
            return Some(out);
        }
    }
}

#[cfg(test)]
mod tests;
