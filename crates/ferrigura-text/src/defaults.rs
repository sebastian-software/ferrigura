//! Verified runtime defaults. Only the CLI and Node hosts supply a download function.
//! A process shares the verified default designs, never a caller's custom fonts.

use crate::{TextError, fonts::FACES};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{ErrorKind, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// SHA-256 of the immutable defaults JSON, including its attribution and licenses.
pub const SHA256: &str = "13eb421fe44b242d180fec6c719c03b5639e6ed3717b354bbef48317ee86c080";
/// Length bound for the download and on-disk object.
pub const SIZE: usize = 2_736_338;

static FONTS: OnceLock<Faces> = OnceLock::new();

/// The verified default faces, in the order of [`FACES`].
#[derive(Debug)]
struct Faces {
    /// The verified package the faces are decoded from; empty for the files of a directory.
    package: Vec<u8>,
    /// Where the package holds the base64 text of each face.
    encoded: [Range<usize>; FACES.len()],
    /// The font files, each decoded when a text first needs it: most diagrams draw one or two.
    files: [OnceLock<Vec<u8>>; FACES.len()],
}

impl Faces {
    /// The font file at `index`, or `None` for an index without a face.
    fn file(&self, index: usize) -> Option<&[u8]> {
        let file = self.files.get(index)?;
        if let Some(file) = file.get() {
            return Some(file);
        }
        let encoded = self.package.get(self.encoded[index].clone())?;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        Some(file.get_or_init(|| decoded))
    }
}

// File identities in FACES order. Verify directory inputs as strictly as the CDN object.
const HASHES: [&str; FACES.len()] = [
    "833dd629a1c45ffdb36a6ae290a12e4e027849ad2eee1feab3ad35ce09c2b400", // FerriguraSans-Light.ttf
    "5ddfede9653480418b0465243844f5acaf23a0c494eb3b39b30f6a53fe8c501d", // FerriguraSans-LightItalic.ttf
    "57158e5ef7cc0786ab2ae8bb96e8e7611f56dbd96c09a4d71b07ea7fc77861eb", // FerriguraSans-Regular.ttf
    "8944fbdcc99d3e3405fbbec1d2e381bd2bbc5a22d6b24db3a351155a1ecfa683", // FerriguraSans-Italic.ttf
    "56b4df95ba286287841ab3da6e105ef78638bda51942c9f5301c00f95cc988a8", // FerriguraSans-Medium.ttf
    "a88ee35e955abe2a44b02f6561bc5a69c6f232e2353473544e44207746b5ac96", // FerriguraSans-MediumItalic.ttf
    "9aff4bd3167478aa44fae4bf444c28339a420b64f000d1db9c56a6b6b90d933f", // FerriguraSans-575.ttf
    "139e88bddf166ff87ef87f04b7d4b6d1db2db806aef6de1f690175cdf30df6ef", // FerriguraSans-575Italic.ttf
    "3d53c15f3c6381596a94878ebd311a1e40fb9862e8148ebecca0c179b4de1e74", // FerriguraSans-SemiBold.ttf
    "12fbd512cb96cb247c782a665dd53d2f25c2e967bf6a244f6721d032f0a964da", // FerriguraSans-SemiBoldItalic.ttf
    "968b6eb097ec813845c36b247ed703f13946595e8d3dd7c0984ea28c4ab76872", // FerriguraSans-Bold.ttf
    "7ff381e41ee1949e17e5dc1e1cd0ff3304526571bb29ac5c5dbcb52f4cbfd99b", // FerriguraSans-BoldItalic.ttf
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
    let files = [const { OnceLock::new() }; FACES.len()];
    for ((face, hash), slot) in FACES.iter().zip(HASHES).zip(&files) {
        let file = path.join(face.file_name());
        let data = crate::FontRegistry::read_font_file(&file).map_err(|e| e.to_string())?;
        if digest(&data) != hash {
            return Err(format!(
                "default font integrity check failed for {}",
                file.display()
            ));
        }
        let _ = slot.set(data);
    }
    Ok(Faces {
        package: Vec::new(),
        encoded: [const { 0..0 }; FACES.len()],
        files,
    })
}

/// Verifies the package and finds its faces. The digest pins every byte, so the base64 texts are
/// valid and can be decoded on first use.
fn decode(data: Vec<u8>) -> Result<Faces, String> {
    if data.len() != SIZE || digest(&data) != SHA256 {
        return Err("default font package integrity check failed".into());
    }
    // The entries are `{"fileName":"<name>","data":"<base64>"}`. No string of an entry holds an
    // escape, so the pieces between the quotes alternate between strings and punctuation, and the
    // base64 text is the fourth piece after the name.
    let pieces: Vec<(usize, &str)> = std::str::from_utf8(&data)
        .map_err(|e| e.to_string())?
        .split('"')
        .scan(0, |next, piece| {
            let start = *next;
            *next += piece.len() + 1;
            Some((start, piece))
        })
        .collect();
    let mut encoded = [const { 0..0 }; FACES.len()];
    for (range, face) in encoded.iter_mut().zip(FACES) {
        let (start, text) = pieces
            .iter()
            .skip_while(|(_, piece)| *piece != face.file_name())
            .nth(4)
            .ok_or("missing default face")?;
        *range = *start..start + text.len();
    }
    Ok(Faces {
        package: data,
        encoded,
        files: [const { OnceLock::new() }; FACES.len()],
    })
}

#[cfg(windows)]
const CACHE_ENV: &str = "LOCALAPPDATA";
#[cfg(not(windows))]
const CACHE_ENV: &str = "XDG_CACHE_HOME";

#[cfg(target_os = "macos")]
const HOME_CACHE_DIR: &str = "Library/Caches";
#[cfg(not(target_os = "macos"))]
const HOME_CACHE_DIR: &str = ".cache";

fn cache_root_from(
    font_cache: Option<std::ffi::OsString>,
    base_env: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
) -> Result<PathBuf, String> {
    if let Some(dir) = font_cache.filter(|d| !d.is_empty()) {
        return Ok(dir.into());
    }
    let base = base_env
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|home| home.join(HOME_CACHE_DIR)))
        .ok_or("set FERRIGURA_FONT_CACHE to a writable cache directory")?;
    Ok(base.join("ferrigura"))
}

fn cache_root() -> Result<PathBuf, String> {
    cache_root_from(
        env::var_os("FERRIGURA_FONT_CACHE"),
        env::var_os(CACHE_ENV),
        env::home_dir(),
    )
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
    // Room for a whole package, so that reading it does not grow and copy the buffer.
    let mut data = Vec::with_capacity(SIZE + 1);
    file.take(SIZE as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    decode(data).map(Some)
}

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn cached_dyn(
    root: &Path,
    fetch: &mut dyn FnMut() -> Result<Vec<u8>, String>,
) -> Result<Faces, String> {
    let path = root.join(format!("{SHA256}.json"));
    let read = || read_cache(&path).map_err(|e| format!("{}: {e}", path.display()));
    if let Some(faces) = read()? {
        return Ok(faces);
    }
    let data = fetch()?;
    let faces = decode(data)?;
    fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let (temp, mut file) = loop {
        let temp = root.join(format!(
            ".defaults-{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    // Publish only complete bytes. A concurrent process may have won the race.
    let result = file
        .write_all(&faces.package)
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
        let mut fetch = Some(fetch);
        cache_root().and_then(|root| {
            cached_dyn(&root, &mut || {
                fetch.take().map_or_else(|| Err(String::new()), |f| f())
            })
        })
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
        .and_then(|faces| faces.file(index))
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
            let path = env::temp_dir().join(format!(
                "ferrigura-defaults-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).expect("create unique scratch directory");
            Self(path)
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
                } else {
                    assert!(name.ends_with(".md") || name.ends_with(".txt"));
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

    fn cached(
        root: &Path,
        mut fetch: impl FnMut() -> Result<Vec<u8>, String>,
    ) -> Result<Faces, String> {
        cached_dyn(root, &mut fetch)
    }

    fn unexpected_fetch() -> Result<Vec<u8>, String> {
        Err("unexpected fetch".into())
    }

    #[test]
    fn cold_and_warm_caches_match_every_pinned_local_face() {
        let root = Scratch::new();
        let expected = directory(fixture_directory()).unwrap();
        let faces = cached(&root.0, || Ok(package().to_vec())).unwrap();
        for (index, hash) in HASHES.iter().enumerate() {
            let bytes = faces.file(index).unwrap();
            assert_eq!(digest(bytes), *hash, "{}", FACES[index].file_name());
            assert!(Some(bytes) == expected.file(index));
        }
        assert!(faces.file(HASHES.len()).is_none());
        assert!(fs::read(root.object()).unwrap() == package());
        let warm = cached(&root.0, unexpected_fetch).unwrap();
        assert!((0..HASHES.len()).all(|index| warm.file(index) == faces.file(index)));
        assert!(unexpected_fetch().is_err());
    }

    #[test]
    fn a_failed_lazy_decode_leaves_the_face_available_for_retry() {
        let mut faces = decode(package().to_vec()).unwrap();
        let first = faces.encoded[0].clone();
        faces.encoded[0] = 0..faces.package.len() + 1;
        assert!(faces.file(0).is_none());
        faces.encoded[0] = 0..1;
        assert!(faces.file(0).is_none());
        faces.encoded[0] = first;
        assert_eq!(digest(faces.file(0).unwrap()), HASHES[0]);
    }

    #[test]
    fn invalid_downloads_are_not_published_and_can_be_retried() {
        let root = Scratch::new();
        let error = cached(&root.0, || Err("offline".into())).unwrap_err();
        assert_eq!(error, "offline");
        let mut tampered = package().to_vec();
        tampered[SIZE / 2] ^= 1;
        for mut data in [package()[..SIZE - 1].to_vec(), tampered] {
            let error = cached(&root.0, || Ok(std::mem::take(&mut data))).unwrap_err();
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
            let error = cached(&root.0, unexpected_fetch).unwrap_err();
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
                for (index, hash) in HASHES.iter().enumerate() {
                    assert_eq!(digest(faces.file(index).unwrap()), *hash);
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

    #[test]
    fn cache_root_and_directory_validation_cover_every_error_and_fallback() {
        use std::ffi::OsString;

        // cache_root_from priority: explicit env > absolute XDG/LOCALAPPDATA > home > error.
        assert_eq!(
            cache_root_from(Some(OsString::from("/custom/cache")), None, None).unwrap(),
            PathBuf::from("/custom/cache")
        );
        assert_eq!(
            cache_root_from(
                Some(OsString::new()),
                Some(OsString::from("/xdg/base")),
                Some(PathBuf::from("/home/u")),
            )
            .unwrap(),
            PathBuf::from("/xdg/base/ferrigura")
        );
        assert_eq!(
            cache_root_from(
                None,
                Some(OsString::from("relative/ignored")),
                Some(PathBuf::from("/home/u")),
            )
            .unwrap(),
            PathBuf::from("/home/u")
                .join(HOME_CACHE_DIR)
                .join("ferrigura")
        );
        assert!(cache_root_from(None, None, None).is_err());
        assert!(cache_root().is_ok());

        // directory() / load_directory() reject missing files and tampered digests.
        let empty = Scratch::new();
        assert!(load_directory(&empty.0).is_err());
        let tampered = Scratch::new();
        for face in FACES {
            let src = fixture_directory().join(face.file_name());
            let mut bytes = fs::read(&src).unwrap();
            if face.file_name() == FACES[0].file_name() {
                bytes[0] ^= 1;
            }
            fs::write(tampered.0.join(face.file_name()), bytes).unwrap();
        }
        let err = load_directory(&tampered.0).unwrap_err().to_string();
        assert!(err.contains("integrity check failed"), "{err}");

        // read_cache rejects a directory at the cache object path and a symlink (Unix O_NOFOLLOW).
        let dir_obj = Scratch::new();
        fs::create_dir(dir_obj.object()).unwrap();
        let err = cached(&dir_obj.0, unexpected_fetch).unwrap_err();
        assert!(err.contains("not a regular font cache file"), "{err}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};

            let link_obj = Scratch::new();
            symlink(fixture_directory(), link_obj.object()).unwrap();
            assert!(cached(&link_obj.0, unexpected_fetch).is_err());

            // create_dir_all fails when the parent directory is read-only.
            let ro_parent = Scratch::new();
            fs::set_permissions(&ro_parent.0, fs::Permissions::from_mode(0o555)).unwrap();
            let mkdir_err =
                cached(&ro_parent.0.join("sub"), || Ok(package().to_vec())).unwrap_err();
            fs::set_permissions(&ro_parent.0, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!mkdir_err.is_empty());

            // Pre-existing temp files trigger the AlreadyExists retry loop cleanly even under
            // concurrent tests advancing NEXT_TEMP_ID.
            let retry = Scratch::new();
            let base_id = NEXT_TEMP_ID.load(Ordering::Relaxed);
            for offset in 0..16 {
                let colliding = retry.0.join(format!(
                    ".defaults-{}-{}.tmp",
                    std::process::id(),
                    base_id + offset
                ));
                fs::write(&colliding, b"taken").unwrap();
            }
            let faces = cached(&retry.0, || Ok(package().to_vec())).unwrap();
            assert!((0..HASHES.len()).all(|index| faces.file(index).is_some()));

            // Read-only cache directory fails create_new with PermissionDenied.
            let ro = Scratch::new();
            fs::set_permissions(&ro.0, fs::Permissions::from_mode(0o555)).unwrap();
            let err = cached(&ro.0, || Ok(package().to_vec())).unwrap_err();
            fs::set_permissions(&ro.0, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!err.is_empty());
        }
    }
}
