//! Starts the development worker with `--self-check` and reads its one hello frame.
//! `cargo test --example worker_probe` checks the reading.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("project root")
        .to_path_buf();
    let worker_dir = root.join("worker");
    let exe = root.join(".venv/Scripts/python.exe");
    match probe_executable(
        &exe,
        &["-m", "voiceweave_worker", "--self-check"],
        &worker_dir,
    ) {
        Ok(version) => println!("Python worker hello: {version}"),
        Err(error) => {
            eprintln!("Worker probe failed: {error}");
            std::process::exit(1);
        }
    }
}

fn probe_executable(exe: &Path, args: &[&str], cwd: &Path) -> Result<String, String> {
    if !exe.is_file() {
        return Err("Worker executable is not installed".into());
    }
    let mut command = Command::new(exe);
    command
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|_| "Could not launch worker")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if child
            .try_wait()
            .map_err(|_| "Could not inspect worker")?
            .is_some()
        {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Worker self-check timed out".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child
        .wait_with_output()
        .map_err(|_| "Could not read worker output")?;
    if !output.status.success() {
        return Err("Worker self-check failed".into());
    }
    hello_version(&output.stdout)
}

fn hello_version(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() < 4 {
        return Err("Worker did not send a hello frame".into());
    }
    let header_len =
        u32::from_le_bytes(bytes[..4].try_into().map_err(|_| "Bad frame length")?) as usize;
    if header_len == 0 || header_len > 65_536 || bytes.len() != 4 + header_len {
        return Err("Invalid worker frame size".into());
    }
    let header: serde_json::Value =
        serde_json::from_slice(&bytes[4..]).map_err(|_| "Invalid worker JSON")?;
    if header.get("v").and_then(|v| v.as_u64()) != Some(1)
        || header.get("kind").and_then(|v| v.as_str()) != Some("hello")
        || header.get("request_id") != Some(&serde_json::Value::Null)
        || header.get("payload_bytes").and_then(|v| v.as_u64()) != Some(0)
    {
        return Err("Worker protocol mismatch".into());
    }
    header
        .get("worker_version")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| "Worker version missing".into())
}

#[cfg(test)]
mod tests {
    use super::hello_version;

    #[test]
    fn rejects_corrupt_worker_reply() {
        assert!(hello_version(&4u32.to_le_bytes()).is_err());
        let json = br#"{"v":1,"kind":"result","request_id":null,"payload_bytes":0}"#;
        let mut bytes = (json.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(json);
        assert!(hello_version(&bytes).is_err());
    }
}
