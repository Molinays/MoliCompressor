use minisign_verify::{PublicKey, Signature};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: updater-verify <pubkey-file> <sig-file> <payload>");
        std::process::exit(2);
    }
    let key_text = std::fs::read_to_string(&args[1]).expect("pubkey file");
    // Il file .pub contiene la stessa stringa base64 incollata in tauri.conf.json:
    // l'ultima riga e' la chiave.
    let key_b64 = key_text
        .lines()
        .last()
        .expect("key line")
        .trim()
        .to_string();
    let public_key = PublicKey::from_base64(&key_b64).expect("decode public key");

    let sig_text = std::fs::read_to_string(&args[2]).expect("signature file");
    let decoded = if sig_text.trim_start().starts_with("untrusted comment") {
        sig_text
    } else {
        use base64_lite::decode;
        decode(&sig_text)
    };
    let signature = Signature::decode(&decoded).expect("decode signature");
    let payload = std::fs::read(&args[3]).expect("payload");

    public_key
        .verify(&payload, &signature, false)
        .expect("signature verify");
    println!(
        "signature OK: file={} trusted={}",
        args[3],
        signature.trusted_comment()
    );
}

mod base64_lite {
    pub fn decode(text: &str) -> String {
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        let mut out = String::new();
        let mut buffer: u32 = 0;
        let mut bits = 0u32;
        for byte in clean {
            if byte == b'=' {
                break;
            }
            let value = TABLE.iter().position(|c| *c == byte).expect("base64 char") as u32;
            buffer = (buffer << 6) | value;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(((buffer >> bits) & 0xFF) as u8 as char);
            }
        }
        out
    }
}
