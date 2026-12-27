use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ed25519_dalek::SigningKey;
use lh_tuf_core::{
    compute_bytes_sha256, decode_public_key_hex, encode_sig_base64, encode_sig_hex,
    generate_keypair, sign_bytes, verify_ed25519_signature,
};

const USAGE: &str = "\
Aiorila-LHLauncher Offline Signer (Ed25519)

USAGE:
  lh-signer keygen [--out-dir <dir>] [--name <stem>] [--force]
  lh-signer sign <file> --key <privkey> [--out <sigfile>] [--format hex|base64]
  lh-signer verify <file> --sig <sigfile> --pubkey <hex_or_file>
";

fn cmd_keygen(args: &[String]) -> Result<(), String> {
    let mut out_dir = PathBuf::from(".");
    let mut stem = "overfield-signing".to_string();
    let mut force = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                i += 1;
                let val = args.get(i).ok_or("Missing value for --out-dir")?;
                out_dir = PathBuf::from(val);
            }
            "--name" => {
                i += 1;
                let val = args.get(i).ok_or("Missing value for --name")?;
                if val.trim().is_empty() || val.contains(['/', '\\', ':']) || val.contains("..") {
                    return Err(format!("Invalid key stem name '{val}'"));
                }
                stem = val.trim().to_string();
            }
            "--force" => force = true,
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }

    fs::create_dir_all(&out_dir).map_err(|e| format!("Failed to create output directory: {e}"))?;
    let priv_path = out_dir.join(format!("{stem}.key"));
    let pub_path = out_dir.join(format!("{stem}.pub"));

    if (priv_path.exists() || pub_path.exists()) && !force {
        return Err(format!(
            "Refusing to overwrite existing key file ('{}' or '{}'). Pass --force if intentional.",
            priv_path.display(),
            pub_path.display()
        ));
    }

    let (signing, verifying) = generate_keypair();
    let priv_hex = hex::encode(signing.to_bytes());
    let pub_bytes = verifying.to_bytes();
    let pub_hex = hex::encode(pub_bytes);
    let fingerprint = compute_bytes_sha256(&pub_bytes);

    fs::write(&priv_path, format!("{priv_hex}\n"))
        .map_err(|e| format!("Failed to write private key: {e}"))?;
    fs::write(&pub_path, format!("{pub_hex}\n"))
        .map_err(|e| format!("Failed to write public key: {e}"))?;

    println!("Generated Ed25519 keypair:");
    println!("  Private key : {}", priv_path.display());
    println!("  Public key  : {}", pub_path.display());
    println!("  Public (hex): {pub_hex}");
    println!("  Fingerprint (SHA-256 of raw pubkey): {fingerprint}");
    println!();
    println!("WARNING: Store {stem}.key offline! NEVER commit it to Git or upload it to CDN.");
    println!("Embed the public key by setting OVERFIELD_ED25519_PUBKEY_HEX={pub_hex} during release build");
    println!("or replacing DEFAULT_EMBEDDED_PUBLIC_KEY_HEX in crates/lh-tuf-core/src/lib.rs.");
    Ok(())
}

fn load_signing_key(path: &Path) -> Result<SigningKey, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read private key '{}': {e}", path.display()))?;
    let trimmed = raw.trim();
    let bytes =
        hex::decode(trimmed).map_err(|e| format!("Private key must be 64-character hex: {e}"))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| "Private key must decode to exactly 32 bytes".to_string())?;
    Ok(SigningKey::from_bytes(&arr))
}

fn cmd_sign(args: &[String]) -> Result<(), String> {
    let file_arg = args.first().ok_or("Missing <file> argument")?;
    let target_file = PathBuf::from(file_arg);
    let mut key_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut format = "hex".to_string();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--key" => {
                i += 1;
                let val = args.get(i).ok_or("Missing value for --key")?;
                key_path = Some(PathBuf::from(val));
            }
            "--out" => {
                i += 1;
                let val = args.get(i).ok_or("Missing value for --out")?;
                out_path = Some(PathBuf::from(val));
            }
            "--format" => {
                i += 1;
                let val = args.get(i).ok_or("Missing value for --format")?;
                format = val.to_ascii_lowercase();
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }

    let key_file = key_path.ok_or("Missing required --key <privkey> option")?;
    let signing = load_signing_key(&key_file)?;
    let payload = fs::read(&target_file)
        .map_err(|e| format!("Failed to read '{}': {e}", target_file.display()))?;
    let sig = sign_bytes(&signing, &payload);
    let encoded = match format.as_str() {
        "hex" => encode_sig_hex(&sig),
        "base64" => encode_sig_base64(&sig),
        other => return Err(format!("Unsupported format '{other}' (use hex or base64)")),
    };

    let dest = out_path.unwrap_or_else(|| {
        let mut s = target_file.as_os_str().to_os_string();
        s.push(".sig");
        PathBuf::from(s)
    });
    fs::write(&dest, format!("{encoded}\n"))
        .map_err(|e| format!("Failed to write signature '{}': {e}", dest.display()))?;
    println!(
        "Signed '{}' -> '{}' ({format})",
        target_file.display(),
        dest.display()
    );
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let file_arg = args.first().ok_or("Missing <file> argument")?;
    let target_file = PathBuf::from(file_arg);
    let mut sig_path: Option<PathBuf> = None;
    let mut pubkey_arg: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--sig" => {
                i += 1;
                sig_path = Some(PathBuf::from(args.get(i).ok_or("Missing value for --sig")?));
            }
            "--pubkey" => {
                i += 1;
                pubkey_arg = Some(args.get(i).ok_or("Missing value for --pubkey")?.clone());
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }

    let sig_file = sig_path.ok_or("Missing --sig <sigfile>")?;
    let pub_raw = pubkey_arg.ok_or("Missing --pubkey <hex_or_file>")?;
    let pub_hex = if Path::new(&pub_raw).is_file() {
        fs::read_to_string(&pub_raw).map_err(|e| format!("Failed to read pubkey file: {e}"))?
    } else {
        pub_raw
    };
    let pub_bytes = decode_public_key_hex(&pub_hex).map_err(|e| e.to_string())?;
    let payload = fs::read(&target_file)
        .map_err(|e| format!("Failed to read '{}': {e}", target_file.display()))?;
    let sig_text = fs::read_to_string(&sig_file)
        .map_err(|e| format!("Failed to read signature '{}': {e}", sig_file.display()))?;
    verify_ed25519_signature(&payload, &sig_text, &pub_bytes).map_err(|e| e.to_string())?;
    println!("Signature VALID for '{}'", target_file.display());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("keygen") => cmd_keygen(&args[1..]),
        Some("sign") => cmd_sign(&args[1..]),
        Some("verify") => cmd_verify(&args[1..]),
        Some("help" | "--help" | "-h") | None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("Unknown command '{other}'.\n\n{USAGE}")),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}
