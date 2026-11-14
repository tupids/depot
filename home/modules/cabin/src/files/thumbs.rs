// SPDX-License-Identifier: GPL-3.0-only

//! Thumbnails as freedesktop.org's spec keeps them: `~/.cache/thumbnails/
//! large/<md5 of the URI>.png`, 256 px, good while its `Thumb::MTime` is
//! the file's. Pictures are shrunk here; anything else goes to the
//! thumbnailers the system lists (`share/thumbnailers/*.thumbnailer`: the
//! player for videos, the reader for PDFs). A file that can't be done is
//! remembered under `fail/` and not tried again until it changes.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

use super::{fs, mime};

pub const SIZE: u32 = 256;

/// A thumbnail as drawn: RGBA, rows top to bottom.
#[derive(Clone, Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Whether a type is worth asking for: pictures always, others when a
/// thumbnailer says it does them.
pub fn can(mime: &str) -> bool {
    picture(mime) || thumbnailer(mime).is_some()
}

fn picture(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/webp")
}

fn cache() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| fs::home().join(".cache"))
        .join("thumbnails")
}

/// The thumbnail of a file: from the cache, else made now (a few hundred
/// milliseconds; run off the UI thread). None for what can't be done.
pub fn get(path: &Path, mime: &str) -> Option<Picture> {
    if path.starts_with(cache()) {
        return None;
    }
    let mtime = std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    let uri = fs::file_uri(path);
    let hash = hex(&md5(uri.as_bytes()));
    let file = cache().join("large").join(format!("{hash}.png"));
    let failed = cache().join("fail/cabin-files").join(format!("{hash}.png"));
    if let Some(picture) = read(&file, mtime) {
        return Some(picture);
    }
    if read_text(&failed).is_some_and(|t| t.mtime == Some(mtime)) {
        return None;
    }
    let made = if picture(mime) {
        shrink(path)
    } else {
        external(path, &uri, mime)
    };
    match made {
        Some(picture) => {
            if let Err(err) = write(&file, &picture, &uri, mtime) {
                tracing::debug!("files: cannot keep the thumbnail of {}: {err}", path.display());
            }
            Some(picture)
        }
        None => {
            let _ = write(
                &failed,
                &Picture {
                    width: 1,
                    height: 1,
                    rgba: vec![0; 4],
                },
                &uri,
                mtime,
            );
            None
        }
    }
}

struct Text {
    mtime: Option<u64>,
}

fn read_text(file: &Path) -> Option<Text> {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).ok()?));
    let reader = decoder.read_info().ok()?;
    let mtime = reader
        .info()
        .uncompressed_latin1_text
        .iter()
        .find(|t| t.keyword == "Thumb::MTime")
        .and_then(|t| t.text.trim().parse().ok());
    Some(Text { mtime })
}

/// A cached thumbnail, if it's of this version of the file.
fn read(file: &Path, mtime: u64) -> Option<Picture> {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).ok()?));
    let mut reader = decoder.read_info().ok()?;
    let fresh = reader
        .info()
        .uncompressed_latin1_text
        .iter()
        .any(|t| t.keyword == "Thumb::MTime" && t.text.trim().parse() == Ok(mtime));
    if !fresh {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(frame.buffer_size());
    to_rgba(frame.width, frame.height, frame.color_type, frame.bit_depth, buffer)
}

fn to_rgba(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    data: Vec<u8>,
) -> Option<Picture> {
    if depth != png::BitDepth::Eight {
        // Rare in thumbnails: the image crate copes with the rest.
        let picture = image::load_from_memory(&data).ok()?.to_rgba8();
        return Some(Picture {
            width,
            height,
            rgba: picture.into_raw(),
        });
    }
    let rgba = match color {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(Picture {
        width,
        height,
        rgba,
    })
}

fn write(file: &Path, picture: &Picture, uri: &str, mtime: u64) -> Result<(), Box<dyn std::error::Error>> {
    let dir = file.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir)?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    // Written aside, then renamed: a reader never sees half a picture.
    let partial = dir.join(format!(".{}.{}", std::process::id(), file.file_name().unwrap_or_default().to_string_lossy()));
    {
        let out = std::io::BufWriter::new(std::fs::File::create(&partial)?);
        let mut encoder = png::Encoder::new(out, picture.width, picture.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.add_text_chunk("Thumb::URI".into(), uri.into())?;
        encoder.add_text_chunk("Thumb::MTime".into(), mtime.to_string())?;
        encoder.add_text_chunk("Software".into(), "cabin-files".into())?;
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&picture.rgba)?;
        writer.finish()?;
    }
    std::fs::rename(&partial, file)?;
    Ok(())
}

/// A picture shrunk to fit 256 px (never enlarged).
fn shrink(path: &Path) -> Option<Picture> {
    // A huge picture costs more to open than its thumbnail is worth.
    if std::fs::metadata(path).ok()?.len() > 200 << 20 {
        return None;
    }
    let picture = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let picture = if picture.width() > SIZE || picture.height() > SIZE {
        picture.thumbnail(SIZE, SIZE)
    } else {
        picture
    };
    let rgba = picture.to_rgba8();
    Some(Picture {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// The thumbnailer for a type: its Exec line.
fn thumbnailer(mime: &str) -> Option<String> {
    static FOUND: std::sync::OnceLock<Vec<(Vec<String>, String)>> = std::sync::OnceLock::new();
    let all = FOUND.get_or_init(|| {
        let mut all = Vec::new();
        for dir in mime::data_dirs() {
            for file in std::fs::read_dir(dir.join("thumbnailers")).into_iter().flatten().flatten() {
                let Ok(text) = std::fs::read_to_string(file.path()) else {
                    continue;
                };
                let (mut types, mut exec, mut try_exec) = (Vec::new(), None, None);
                for line in text.lines() {
                    match line.split_once('=') {
                        Some(("MimeType", v)) => {
                            types = v.split(';').filter(|t| !t.is_empty()).map(str::to_owned).collect();
                        }
                        Some(("Exec", v)) => exec = Some(v.trim().to_owned()),
                        Some(("TryExec", v)) => try_exec = Some(v.trim().to_owned()),
                        _ => {}
                    }
                }
                let runs = try_exec.is_none_or(|t| {
                    Path::new(&t).is_absolute() && Path::new(&t).exists()
                        || std::env::var_os("PATH").is_some_and(|p| {
                            std::env::split_paths(&p).any(|d| d.join(&t).exists())
                        })
                });
                if let Some(exec) = exec.filter(|_| runs) {
                    all.push((types, exec));
                }
            }
        }
        all
    });
    let lineage = mime::lineage(mime);
    all.iter()
        .find(|(types, _)| types.iter().any(|t| lineage.iter().any(|l| l == t)))
        .map(|(_, exec)| exec.clone())
}

/// A thumbnailer's picture: it writes a PNG where told, in at most 15 s.
fn external(path: &Path, uri: &str, mime: &str) -> Option<Picture> {
    let exec = thumbnailer(mime)?;
    let out = std::env::temp_dir().join(format!(
        "cabin-thumb-{}-{}.png",
        std::process::id(),
        hex(&md5(uri.as_bytes()))
    ));
    let args: Vec<String> = exec
        .split_whitespace()
        .map(|word| {
            word.replace("%i", &path.to_string_lossy())
                .replace("%u", uri)
                .replace("%o", &out.to_string_lossy())
                .replace("%s", &SIZE.to_string())
        })
        .collect();
    let (program, rest) = args.split_first()?;
    let mut child = std::process::Command::new(program)
        .args(rest)
        .env_remove("LD_LIBRARY_PATH")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let finished = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if started.elapsed() > Duration::from_secs(15) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(_) => break false,
        }
    };
    let picture = finished
        .then(|| image::open(&out).ok())
        .flatten()
        .map(|p| {
            let p = if p.width() > SIZE || p.height() > SIZE {
                p.thumbnail(SIZE, SIZE)
            } else {
                p
            };
            let rgba = p.to_rgba8();
            Picture {
                width: rgba.width(),
                height: rgba.height(),
                rgba: rgba.into_raw(),
            }
        });
    let _ = std::fs::remove_file(&out);
    picture
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// MD5, which the spec names thumbnails by (RFC 1321).
pub fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64)
        .map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32)
        .collect();
    let mut message = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in message.chunks_exact(64) {
        let m: Vec<u32> = chunk
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, word) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_the_rfc() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(&md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
        // The spec's own example.
        assert_eq!(
            hex(&md5(b"file:///home/jens/photos/me.png")),
            "c6ee772d9e49320e97ec29a7eb5b1697"
        );
    }

    #[test]
    fn thumbnails_keep_their_stamp() {
        let dir = std::env::temp_dir().join(format!("cabin-thumbs-{}", std::process::id()));
        let file = dir.join("t.png");
        let picture = Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 128],
        };
        write(&file, &picture, "file:///x", 42).unwrap();
        let back = read(&file, 42).unwrap();
        assert_eq!((back.width, back.height, back.rgba), (2, 1, picture.rgba));
        assert!(read(&file, 43).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
