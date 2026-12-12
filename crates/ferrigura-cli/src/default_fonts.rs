//! First-use download for the CLI. Only the host chooses a cache or permits I/O.
use ferrigura::default_fonts::{SHA256, SIZE, ensure_with};
use std::time::Duration;

pub(crate) fn ensure() -> Result<(), String> {
    ensure_with(|| {
        if std::env::var_os("FERRIGURA_OFFLINE").is_some_and(|s| s != "0") {
            return Err(
                "offline default font cache miss: warm the cache online or supply fonts explicitly"
                    .into(),
            );
        }
        let url = format!(
            "https://assets.sebastian-software.com/ferrigura/fonts/defaults/1.0.0/{SHA256}.json"
        );
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        let mut response = ureq::Agent::get(&agent, &url)
            .call()
            .map_err(|e| format!("cannot fetch default fonts: {e}"))?;
        if response.status() != 200 {
            return Err(format!(
                "default font download returned HTTP {}",
                response.status()
            ));
        }
        response
            .body_mut()
            .with_config()
            .limit(SIZE as u64)
            .read_to_vec()
            .map_err(|e| format!("cannot read default fonts: {e}"))
    })
    .map_err(|e| e.to_string())
}
