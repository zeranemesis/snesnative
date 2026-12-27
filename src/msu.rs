//! MSU-1: music and data that fans add to games, read from files beside the ROM: name.msu, name-1.pcm, name-2.pcm...
use std::{fs::File, io::{Read, Seek, SeekFrom}, path::PathBuf};

#[derive(Default)]
pub struct Msu {
    /// Path of the files without what follows the name; none without a .msu file.
    base: Option<PathBuf>, data: Option<File>, seek: u32, room: Vec<u8>, at: usize,
    /// Track in memory: 44100 samples per second in stereo, after 8 bytes that hold where to repeat from.
    track: Vec<u8>, number: u16, pos: u64, volume: u8, playing: bool, again: bool, missing: bool,
}

impl Msu {
    pub fn open(base: PathBuf) -> Msu {
        let data = File::open(base.with_file_name(name(&base, ".msu"))).ok();
        Msu { base: data.is_some().then_some(base), data, ..Msu::default() }
    }
    pub fn read(&mut self, r: u32) -> Option<u8> {
        self.base.as_ref()?;
        Some(match r & 7 {
            0 => 1 | (self.missing as u8) << 3 | (self.playing as u8) << 4 | (self.again as u8) << 5,
            1 => {
                if self.at == self.room.len() {
                    self.room.resize(1 << 16, 0);
                    self.at = 0;
                    let n = self.data.as_mut()?.read(&mut self.room).unwrap_or(0);
                    self.room.truncate(n);
                }
                let v = self.room.get(self.at).copied().unwrap_or(0);
                self.at = (self.at + 1).min(self.room.len());
                v
            }
            k => b"S-MSU1"[k as usize - 2],
        })
    }
    pub fn write(&mut self, r: u32, v: u8) {
        let Some(base) = &self.base else { return };
        match r & 7 {
            k @ 0..=3 => {
                self.seek = self.seek & !(255 << (k * 8)) | (v as u32) << (k * 8);
                if k == 3 { if let Some(f) = &mut self.data { let _ = f.seek(SeekFrom::Start(self.seek as u64)); } self.room.clear(); self.at = 0; }
            }
            4 => self.number = self.number & 0xFF00 | v as u16,
            5 => {
                self.number = self.number & 255 | (v as u16) << 8;
                self.track = std::fs::read(base.with_file_name(name(base, &format!("-{}.pcm", self.number)))).unwrap_or_default();
                self.missing = self.track.len() < 12 || !self.track.starts_with(b"MSU1");
                (self.pos, self.playing, self.again) = (0, false, false);
            }
            6 => self.volume = v,
            _ => { self.playing = v & 1 != 0 && !self.missing; self.again = v & 2 != 0; }
        }
    }
    /// Adds the music to the sound of a picture.
    pub fn mix(&mut self, out: &mut [[i16; 2]]) {
        if !self.playing { return; }
        let sample = |t: &[u8], n: u64| -> Option<[i32; 2]> { let b = t.get(8 + n as usize * 4..)?.get(..4)?; Some([i16::from_le_bytes([b[0], b[1]]) as i32, i16::from_le_bytes([b[2], b[3]]) as i32]) };
        for o in out {
            let Some(a) = sample(&self.track, self.pos >> 16) else {
                let from = u32::from_le_bytes([self.track[4], self.track[5], self.track[6], self.track[7]]) as u64;
                if !self.again || sample(&self.track, from).is_none() { self.playing = false; return; }
                self.pos = from << 16;
                continue;
            };
            let (b, k) = (sample(&self.track, (self.pos >> 16) + 1).unwrap_or(a), (self.pos & 0xFFFF) as i64);
            for c in 0..2 { let v = a[c] as i64 + ((b[c] - a[c]) as i64 * k >> 16); o[c] = (o[c] as i64 + v * self.volume as i64 / 255).clamp(-32768, 32767) as i16; }
            self.pos += (44100 << 16) / 32000;
        }
    }
}
/// `with_extension` would cut names that hold a dot.
fn name(base: &std::path::Path, end: &str) -> String { base.file_name().unwrap_or_default().to_string_lossy().into_owned() + end }

#[test]
fn music_repeats() {
    let dir = std::env::temp_dir().join(format!("snes-msu-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Jeu v1.0.msu"), [7, 8, 9]).unwrap();
    std::fs::write(dir.join("Jeu v1.0-2.pcm"), [&b"MSU1"[..], &1u32.to_le_bytes(), &[0, 1, 0, 2].repeat(100)].concat()).unwrap();
    let mut m = Msu::open(dir.join("Jeu v1.0"));
    for (r, v) in [(0, 1), (1, 0), (2, 0), (3, 0), (4, 2), (5, 0), (6, 255), (7, 3)] { m.write(r, v); }
    assert_eq!([0, 1, 1, 1, 2, 7].map(|r| m.read(r).unwrap()), [0x31, 8, 9, 0, b'S', b'1']);
    let mut out = [[0; 2]; 500];
    m.mix(&mut out);
    assert!(out[499] == [256, 512] && m.playing);
    m.write(4, 3); m.write(5, 0);
    assert_eq!(m.read(0), Some(9));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(Msu::open(dir.join("Jeu")).read(0).is_none());
}
