//! Verified runtime defaults. Only the CLI and Node hosts supply a download function.
//! A process shares the exact historical designs, never a caller's custom fonts.

use crate::{TextError, fonts::FACES};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// SHA-256 of the immutable defaults JSON, including its attribution and licenses.
pub const SHA256: &str = "3073d66c335c01cfb2cb140ee0a74a5f5d39e04651e089623a46e1c04e874ad2";
/// Length bound for the download and on-disk object.
pub const SIZE: usize = 1_879_137;

type Faces = Vec<Vec<u8>>;
static FONTS: OnceLock<Faces> = OnceLock::new();

// File identities in FACES order. Verify directory inputs as strictly as the CDN object.
const HASHES: [&str; 11] = [
    "588403d7e45996371969fc5fc287937a4beeef69c6409c87ea68f4d6fdca21f4", // LexicaUltralegible-Regular.ttf
    "12b1e2a8ab52a322869b09c6da39dbfd0257ea01c3147fd27889606e3f2f9d8e", // LexicaUltralegible-Italic.ttf
    "d59de12fd9785e27cc26dbd4337aca5a69dc73b49af9a19c14eb143966b4bbf4", // LexicaUltralegible-Bold.ttf
    "351401f2de965114f56332be8a15cb0990892464609a76c426eb158b915868a0", // LexicaUltralegible-BoldItalic.ttf
    "2c9a7b9fabebd5c746a808d8a1ef2f52e618850caad6ec4fd9f5c48f56e1c1af", // AtkinsonHyperlegibleMono-Regular.ttf
    "356060ab70ae62e4460dd824ec1b734af24e5c3355a8302700151d35d1382dd4", // AtkinsonHyperlegibleMono-Italic.ttf
    "51ad68fafd7ec68051f64983c9c23182a7084268b5cdb0a154dbd53ade079da6", // AtkinsonHyperlegibleMono-Bold.ttf
    "1286feda7848b1078576f2293201dff9428dad309c63220ed0825b771994a9a6", // AtkinsonHyperlegibleMono-BoldItalic.ttf
    "e58bb5269af4dde2fb5fec207f9794b227ddae597dd56a50fd86224d72d2ed36", // NotoSansMath-Regular-Arrows.ttf
    "d65509d5d2637602bb1458df8bd71ccb0f67be0520f0926658904fe514fe23a4", // NotoSansSymbols2-Regular-TextSymbols.ttf
    "ac0cb417936739fd190631e30a7c2e212b185d3122a0c2a6284331200756e143", // TwemojiMozilla-COLRv0-Emoji.ttf
];

fn digest(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn directory(path: &Path) -> Result<Faces, String> {
    FACES
        .iter()
        .zip(HASHES)
        .map(|(face, hash)| {
            let file = path.join(face.file_name());
            let data = crate::FontRegistry::read_font_file(&file).map_err(|e| e.to_string())?;
            if digest(&data) != hash {
                return Err(format!(
                    "default font integrity check failed for {}",
                    file.display()
                ));
            }
            Ok(data)
        })
        .collect()
}

fn decode(data: &[u8]) -> Result<Faces, String> {
    if data.len() != SIZE || digest(data) != SHA256 {
        return Err("default font package integrity check failed".into());
    }
    let package: serde_json::Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    let entries = package["fonts"].as_array().ok_or("missing default fonts")?;
    FACES
        .iter()
        .map(|face| {
            let encoded = entries
                .iter()
                .find(|f| f["fileName"] == face.file_name())
                .and_then(|f| f["data"].as_str())
                .ok_or("missing default face")?;
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|e| e.to_string())
        })
        .collect()
}

fn cache_root() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("FERRIGURA_FONT_CACHE").filter(|d| !d.is_empty()) {
        return Ok(dir.into());
    }
    let base = env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_CACHE_HOME"
    })
    .map(PathBuf::from)
    .filter(|p| p.is_absolute())
    .or_else(|| {
        env::home_dir().map(|home| {
            home.join(if cfg!(target_os = "macos") {
                "Library/Caches"
            } else {
                ".cache"
            })
        })
    })
    .ok_or("set FERRIGURA_FONT_CACHE to a writable cache directory")?;
    Ok(base.join("ferrigura"))
}

fn read_cache(path: &Path) -> Result<Option<Faces>, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err("not a regular font cache file".into());
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("not a regular font cache file".into());
    }
    let mut data = Vec::new();
    file.take(SIZE as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    decode(&data).map(Some)
}

fn cached(root: &Path, fetch: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Faces, String> {
    let path = root.join(format!("{SHA256}.json"));
    let read = || read_cache(&path).map_err(|e| format!("{}: {e}", path.display()));
    if let Some(faces) = read()? {
        return Ok(faces);
    }
    let data = fetch()?;
    let faces = decode(&data)?;
    fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let temp = root.join(format!(
            ".defaults-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    // Publish only complete bytes. A concurrent process may have won the race.
    let result = file
        .write_all(&data)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            fs::hard_link(&temp, &path)
        });
    let _ = fs::remove_file(temp);
    match result {
        Ok(()) => Ok(faces),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            read()?.ok_or_else(|| "default font cache entry disappeared".into())
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Initialize the process-wide default faces from a local directory or a verified cache.
/// On a cache miss the host callback can supply the pinned JSON bytes. Explicitly registered
/// fonts do not use this path. Failed attempts can be retried.
///
/// # Errors
/// Returns an error on missing, unreadable, or invalid default data.
pub fn ensure_with(fetch: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<(), TextError> {
    if FONTS.get().is_some() {
        return Ok(());
    }
    let result = if let Some(dir) = env::var_os("FERRIGURA_FONT_DIR") {
        if dir.is_empty() {
            return Err(TextError::Registration(
                "FERRIGURA_FONT_DIR is empty".into(),
            ));
        }
        directory(Path::new(&dir))
    } else {
        cache_root().and_then(|root| cached(&root, fetch))
    };
    let faces = result.map_err(TextError::Registration)?;
    let _ = FONTS.set(faces);
    Ok(())
}

/// Verify a directory of default faces and initialize the process without a cache.
/// Concurrent initializers may race. Every successful source supplies identical bytes.
///
/// # Errors
/// Returns an error if any file is missing, unreadable, or has the wrong digest.
pub fn load_directory(path: &Path) -> Result<(), TextError> {
    let faces = directory(path).map_err(TextError::Registration)?;
    let _ = FONTS.set(faces);
    Ok(())
}

/// Load local defaults without network access.
///
/// # Errors
/// Register fonts explicitly or populate the default cache before rendering.
pub fn ensure_local() -> Result<(), TextError> {
    ensure_with(|| {
        Err("default fonts unavailable: register fonts, set FERRIGURA_FONT_DIR or populate the cache with the CLI".into())
    })
}

pub(crate) fn bytes(index: usize) -> Result<&'static [u8], TextError> {
    if index >= FACES.len() {
        return Err(TextError::InvalidFont);
    }
    if FONTS.get().is_none() {
        ensure_local()?;
    }
    FONTS
        .get()
        .and_then(|faces| faces.get(index))
        .map(Vec::as_slice)
        .ok_or(TextError::InvalidFont)
}

#[cfg(test)]
fn fixture_directory() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/defaults/fonts"
    ))
}

#[cfg(test)]
pub(crate) fn load_fixtures() {
    static LOADED: OnceLock<()> = OnceLock::new();
    LOADED.get_or_init(|| {
        load_directory(fixture_directory()).expect("verified default font fixtures load");
    });
}

#[cfg(test)]
pub(crate) fn fixture_face(
    family: crate::FontFamily,
    weight: crate::FontWeight,
    style: crate::FontStyle,
) -> &'static crate::Face {
    load_fixtures();
    crate::face(family, weight, style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let path = env::temp_dir().join(format!(
                    "ferrigura-defaults-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("cannot create test directory: {e}"),
                }
            }
        }

        fn object(&self) -> PathBuf {
            self.0.join(format!("{SHA256}.json"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    // Reproduce defaultFonts() in tools/font-catalog/catalog.mjs from the checkout.
    // The CDN digest covers property order, normalized notices and the final newline.
    fn package() -> &'static [u8] {
        static PACKAGE: OnceLock<Vec<u8>> = OnceLock::new();
        PACKAGE.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/defaults");
            let mut names: Vec<_> = fs::read_dir(fixture_directory())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            let mut notices = std::collections::BTreeMap::new();
            let mut notice = |path: String| {
                let text = fs::read_to_string(root.join(&path)).unwrap();
                notices.insert(path, text.replace("\r\n", "\n").replace('\r', "\n"));
            };
            notice("NOTICE.md".into());
            let mut fonts = Vec::new();
            for name in names {
                if name.ends_with(".ttf") {
                    let bytes = fs::read(fixture_directory().join(&name)).unwrap();
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    let file = serde_json::to_string(&name).unwrap();
                    fonts.push(format!(r#"{{"fileName":{file},"data":"{data}"}}"#));
                } else if name.ends_with(".md") || name.ends_with(".txt") {
                    notice(format!("fonts/{name}"));
                }
            }
            let notices = serde_json::to_string(&notices).unwrap();
            let fonts = fonts.join(",");
            let json = format!(r#"{{"schemaVersion":1,"fonts":[{fonts}],"notices":{notices}}}"#);
            let mut data = json.into_bytes();
            data.push(b'\n');
            assert_eq!(data.len(), SIZE);
            assert_eq!(digest(&data), SHA256);
            data
        })
    }

    #[test]
    fn cold_and_warm_caches_match_every_pinned_local_face() {
        let root = Scratch::new();
        let expected = directory(fixture_directory()).unwrap();
        let faces = cached(&root.0, || Ok(package().to_vec())).unwrap();
        assert_eq!(faces.len(), HASHES.len());
        for (index, bytes) in faces.iter().enumerate() {
            assert_eq!(digest(bytes), HASHES[index], "{}", FACES[index].file_name());
            assert!(bytes == &expected[index]);
        }
        assert!(fs::read(root.object()).unwrap() == package());
        let warm = cached(&root.0, || panic!("warm cache fetched again")).unwrap();
        assert!(warm == faces);
    }

    #[test]
    fn invalid_downloads_are_not_published_and_can_be_retried() {
        let root = Scratch::new();
        let error = cached(&root.0, || Err("offline".into())).unwrap_err();
        assert_eq!(error, "offline");
        let mut tampered = package().to_vec();
        tampered[SIZE / 2] ^= 1;
        for data in [package()[..SIZE - 1].to_vec(), tampered] {
            let error = cached(&root.0, || Ok(data)).unwrap_err();
            assert!(error.contains("integrity"), "{error}");
        }
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
        cached(&root.0, || Ok(package().to_vec())).unwrap();
        assert!(fs::read(root.object()).unwrap() == package());
    }

    #[test]
    fn corrupt_cache_entries_are_neither_refetched_nor_overwritten() {
        let root = Scratch::new();
        let mut tampered = package().to_vec();
        tampered[SIZE / 2] ^= 1;
        let mut oversized = package().to_vec();
        oversized.push(0);
        for data in [package()[..SIZE - 1].to_vec(), tampered, oversized] {
            fs::write(root.object(), &data).unwrap();
            let error = cached(&root.0, || panic!("unexpected fetch")).unwrap_err();
            assert!(error.contains("integrity"), "{error}");
            assert!(fs::read(root.object()).unwrap() == data);
        }
    }

    #[test]
    fn concurrent_cold_writers_publish_one_verified_object() {
        let root = Scratch::new();
        let data = package();
        let gate = Barrier::new(4);
        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        cached(&root.0, || {
                            // Hold every writer after its cache miss, before any can publish.
                            gate.wait();
                            Ok(data.to_vec())
                        })
                    })
                })
                .collect();
            for writer in writers {
                let faces = writer.join().unwrap().unwrap();
                assert_eq!(faces.len(), HASHES.len());
                for (bytes, hash) in faces.iter().zip(HASHES) {
                    assert_eq!(digest(bytes), hash);
                }
            }
        });
        assert!(fs::read(root.object()).unwrap() == data);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn a_losing_writer_verifies_the_winner_and_keeps_its_bytes() {
        let root = Scratch::new();
        let error = cached(&root.0, || {
            fs::write(root.object(), b"corrupt winner").unwrap();
            Ok(package().to_vec())
        })
        .unwrap_err();
        assert!(error.contains("integrity"), "{error}");
        assert_eq!(fs::read(root.object()).unwrap(), b"corrupt winner");
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }
}
