//! Recording file format (.aimrec). Plain and platform independent.
//!
//! Layout: 8-byte magic "AIMREC01", u32 little-endian header length, header
//! text (key=value lines), then 10-byte records:
//!   u32 dt_us (time since previous record, microseconds, saturating)
//!   i16 dx, i16 dy (raw mouse counts, as Windows Raw Input reports them)
//!   u8 flags, u8 device index

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const MAGIC: &[u8; 8] = b"AIMREC01";

pub const L_DOWN: u8 = 1;
pub const L_UP: u8 = 2;
pub const R_DOWN: u8 = 4;
pub const R_UP: u8 = 8;
/// The game window was in front when this record was taken.
pub const FOCUS: u8 = 16;
/// The Windows mouse pointer was visible (menus, desktop).
pub const CURSOR_VISIBLE: u8 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ev {
    pub t_us: u64,
    pub dx: i16,
    pub dy: i16,
    pub flags: u8,
    pub dev: u8,
}

impl Ev {
    pub fn moved(&self) -> bool {
        self.dx != 0 || self.dy != 0
    }
}

pub struct Writer {
    out: BufWriter<File>,
    last_t: u64,
    pub count: u64,
}

impl Writer {
    pub fn create(path: &Path, header: &BTreeMap<String, String>) -> std::io::Result<Writer> {
        let f = File::create(path)?;
        let mut out = BufWriter::with_capacity(64 * 1024, f);
        let mut h = String::new();
        for (k, v) in header {
            h.push_str(k);
            h.push('=');
            h.push_str(&v.replace(['\r', '\n'], " "));
            h.push('\n');
        }
        out.write_all(MAGIC)?;
        out.write_all(&(h.len() as u32).to_le_bytes())?;
        out.write_all(h.as_bytes())?;
        Ok(Writer { out, last_t: 0, count: 0 })
    }

    pub fn push(&mut self, e: &Ev) -> std::io::Result<()> {
        let dt = e.t_us.saturating_sub(self.last_t).min(u32::MAX as u64) as u32;
        self.last_t = e.t_us;
        let mut b = [0u8; 10];
        b[0..4].copy_from_slice(&dt.to_le_bytes());
        b[4..6].copy_from_slice(&e.dx.to_le_bytes());
        b[6..8].copy_from_slice(&e.dy.to_le_bytes());
        b[8] = e.flags;
        b[9] = e.dev;
        self.count += 1;
        self.out.write_all(&b)
    }

    pub fn finish(mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

pub struct Recording {
    pub header: BTreeMap<String, String>,
    pub events: Vec<Ev>,
}

impl Recording {
    pub fn get_f64(&self, key: &str, default: f64) -> f64 {
        self.header.get(key).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(default)
    }
    pub fn get(&self, key: &str) -> String {
        self.header.get(key).cloned().unwrap_or_default()
    }
}

pub fn read(path: &Path) -> std::io::Result<Recording> {
    let f = File::open(path)?;
    let mut r = BufReader::with_capacity(256 * 1024, f);
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not an Aim Lens recording"));
    }
    let mut lb = [0u8; 4];
    r.read_exact(&mut lb)?;
    let hl = u32::from_le_bytes(lb) as usize;
    if hl > 1 << 20 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "bad header"));
    }
    let mut hb = vec![0u8; hl];
    r.read_exact(&mut hb)?;
    let mut header = BTreeMap::new();
    for line in String::from_utf8_lossy(&hb).lines() {
        if let Some((k, v)) = line.split_once('=') {
            header.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let mut events = Vec::new();
    let mut t = 0u64;
    let mut b = [0u8; 10];
    loop {
        match r.read_exact(&mut b) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break, // a cut-off last record is fine
            Err(e) => return Err(e),
        }
        t += u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64;
        events.push(Ev {
            t_us: t,
            dx: i16::from_le_bytes([b[4], b[5]]),
            dy: i16::from_le_bytes([b[6], b[7]]),
            flags: b[8],
            dev: b[9],
        });
    }
    Ok(Recording { header, events })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let p = std::env::temp_dir().join("aimlens_rt.aimrec");
        let mut h = BTreeMap::new();
        h.insert("dpi".to_string(), "800".to_string());
        let mut w = Writer::create(&p, &h).unwrap();
        let evs = vec![
            Ev { t_us: 10, dx: 3, dy: -2, flags: FOCUS, dev: 0 },
            Ev { t_us: 1010, dx: -32768, dy: 32767, flags: L_DOWN, dev: 1 },
        ];
        for e in &evs {
            w.push(e).unwrap();
        }
        w.finish().unwrap();
        let r = read(&p).unwrap();
        assert_eq!(r.events, evs);
        assert_eq!(r.get_f64("dpi", 0.0), 800.0);
    }
}
