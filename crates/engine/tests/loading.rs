//! Every key press drops the request before it, also while the model loads.

use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

use kammil_engine::{Llama, LlamaConfig};

#[tokio::test]
async fn typing_on_does_not_load_the_model_again() {
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join("never-ready");
    let starts = program.with_extension("starts");
    let _ = std::fs::remove_file(&starts);
    std::fs::write(&program, "#!/bin/sh\necho started >> \"$0.starts\"\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

    let llama = Llama::new(LlamaConfig { program, model: "none".into(), idle: Duration::ZERO }).unwrap();
    for _ in 0..5 {
        assert!(tokio::time::timeout(Duration::from_millis(200), llama.warm_up()).await.is_err());
        // The regular look for an unused model has to leave this one alone.
        tokio::time::timeout(Duration::from_secs(1), llama.rest()).await.expect("must not wait for the model");
    }
    assert_eq!(std::fs::read_to_string(starts).unwrap().lines().count(), 1);
}
