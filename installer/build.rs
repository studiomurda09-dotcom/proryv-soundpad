// Встраиваем собранный Proryv Soundpad.exe внутрь установщика.
// Путь берётся из переменной PAYLOAD (её выставляет build.ps1).
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=PAYLOAD");
    let path = match env::var("PAYLOAD") {
        Ok(p) if !p.is_empty() => {
            println!("cargo:rerun-if-changed={p}");
            PathBuf::from(p)
        }
        _ => {
            // Без PAYLOAD собираем «пустой» установщик — удобно для разработки интерфейса.
            let p = PathBuf::from(env::var("OUT_DIR").unwrap()).join("empty.bin");
            fs::write(&p, b"").unwrap();
            p
        }
    };
    println!("cargo:rustc-env=PAYLOAD_PATH={}", path.display());
    tauri_build::build()
}
