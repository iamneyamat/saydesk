//! Encrypted phone link, the same on Wi-Fi and through the relay.
//!
//! Both sides know the pairing code (about 99 random bits, shared by
//! QR). Neither the code nor anything derived from it is sent; each
//! side only sends a fresh random number and an X25519 public key made
//! for this one connection:
//!
//!   phone -> PC  {"type":"secure_hello","v":1,"n":"<32 hex>","k":"<64 hex>"}
//!   PC -> phone  {"type":"secure_ready","v":1,"n":"<32 hex>","k":"<64 hex>"}
//!
//!   code key  = SHA-256("saydesk-secure-v1:" + code)
//!   master    = HMAC-SHA256(code key, "saydesk-x25519-v1" | shared secret
//!                                     | phone k | PC k)
//!   phone key = HMAC-SHA256(master, "phone:" + phone n + ":" + PC n)
//!   PC key    = HMAC-SHA256(master, "pc:" + phone n + ":" + PC n)
//!
//! Every later message is a binary frame, ChaCha20-Poly1305 (RFC 8439):
//!
//!   "SDX1" | counter u64 LE | ciphertext + 16-byte tag
//!   nonce = 4 zero bytes | counter u64 LE; the counter only goes up
//!   plaintext = 0 | UTF-8 text   or   1 | binary (voice)
//!
//! The relay knows other hashes of the code (room, verifier), which do
//! not give the master key. It still sees sizes, times and addresses.
//! Whoever learns the pairing code later still cannot read traffic
//! recorded earlier, because the X25519 secrets are gone by then.
//!
//! An app from before the key exchange sends no "k"; master is the code
//! key then. The PC says "kx":1 inside the encrypted hello_ack, so a
//! phone notices when its "k" was taken out on the way.

use crate::protocol::Frame;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

pub const MAGIC: &[u8; 4] = b"SDX1";
const HEADER: usize = 12;
/// A command saved for a sleeping PC is refused after this long.
const SAVED_COMMAND_MAX_AGE_MS: i64 = 16 * 60 * 1000;

type Master = [u8; 32];

fn code_key(code: &str) -> Master {
    Sha256::digest(format!("saydesk-secure-v1:{}", code.trim()).as_bytes()).into()
}

fn hmac(key: &Master, parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn derive(master: &Master, label: &str) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(Key::from_slice(&hmac(master, &[label.as_bytes()])))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// One side of one handshake: what it says, and the secret it keeps
/// until the other side has answered.
pub struct Offer {
    nonce: String,
    secret: StaticSecret,
}

impl Offer {
    pub fn fresh() -> Option<Self> {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).ok()?;
        Some(Self::fixed(&crate::protocol::short_id(), secret))
    }

    fn fixed(nonce: &str, secret: [u8; 32]) -> Self {
        Self { nonce: nonce.into(), secret: StaticSecret::from(secret) }
    }

    fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.secret).to_bytes()
    }

    pub fn message(&self, kind: &str) -> String {
        json!({"type": kind, "v": 1, "n": self.nonce, "k": hex(&self.public())}).to_string()
    }

    /// The master key of this connection. `None` = the other side sent
    /// something that is not a usable public key.
    fn master(&self, code: &str, theirs: Option<&Value>, i_am_phone: bool) -> Option<Master> {
        let code_key = code_key(code);
        let Some(theirs) = theirs else { return Some(code_key) };
        let theirs: [u8; 32] = unhex(theirs.as_str()?)?.try_into().ok()?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(theirs));
        if !shared.was_contributory() {
            return None;
        }
        let mine = self.public();
        let (phone, pc) = if i_am_phone { (&mine, &theirs) } else { (&theirs, &mine) };
        Some(hmac(&code_key, &[b"saydesk-x25519-v1", shared.as_bytes(), phone, pc]))
    }
}

fn nonce(counter: u64) -> Nonce {
    let mut bytes = [0u8; 12];
    bytes[4..].copy_from_slice(&counter.to_le_bytes());
    *Nonce::from_slice(&bytes)
}

pub struct Sealer {
    cipher: ChaCha20Poly1305,
    counter: u64,
}

pub struct Opener {
    cipher: ChaCha20Poly1305,
    last: u64,
}

impl Sealer {
    pub fn seal(&mut self, frame: &Frame) -> Frame {
        let (kind, body) = match frame {
            Frame::Text(text) => (0u8, text.as_bytes()),
            Frame::Binary(data) => (1u8, data.as_slice()),
        };
        let mut plain = Vec::with_capacity(body.len() + 1);
        plain.push(kind);
        plain.extend_from_slice(body);
        self.counter += 1;
        let sealed = self
            .cipher
            .encrypt(&nonce(self.counter), plain.as_slice())
            .expect("frame far below the cipher limit");
        let mut out = Vec::with_capacity(HEADER + sealed.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.counter.to_le_bytes());
        out.extend_from_slice(&sealed);
        Frame::Binary(out)
    }
}

impl Opener {
    /// `None` = wrong key, changed on the way, or replayed.
    pub fn open(&mut self, data: &[u8]) -> Option<Frame> {
        if data.len() < HEADER || !data.starts_with(MAGIC) {
            return None;
        }
        let counter = u64::from_le_bytes(data[4..HEADER].try_into().ok()?);
        if counter <= self.last {
            return None;
        }
        let plain = self.cipher.decrypt(&nonce(counter), &data[HEADER..]).ok()?;
        self.last = counter;
        let (kind, body) = plain.split_first()?;
        match kind {
            0 => String::from_utf8(body.to_vec()).ok().map(Frame::Text),
            1 => Some(Frame::Binary(body.to_vec())),
            _ => None,
        }
    }
}

fn link(master: &Master, phone: &str, pc: &str) -> (ChaCha20Poly1305, ChaCha20Poly1305) {
    (
        derive(master, &format!("phone:{phone}:{pc}")),
        derive(master, &format!("pc:{phone}:{pc}")),
    )
}

fn is_nonce(n: &str) -> bool {
    n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit())
}

/// PC side: answer a `secure_hello`. Returns the clear reply and the
/// keys for everything after it.
pub fn accept(code: &str, hello: &Value) -> Option<(String, Sealer, Opener)> {
    let phone = hello.get("n").and_then(|v| v.as_str()).filter(|n| is_nonce(n))?;
    if hello.get("v").and_then(|v| v.as_u64()) != Some(1) {
        return None;
    }
    let mine = Offer::fresh()?;
    let theirs = hello.get("k");
    let master = mine.master(code, theirs, false)?;
    let (phone_key, pc_key) = link(&master, phone, &mine.nonce);
    let ready = match theirs {
        Some(_) => mine.message("secure_ready"),
        None => json!({"type": "secure_ready", "v": 1, "n": mine.nonce}).to_string(),
    };
    Some((
        ready,
        Sealer { cipher: pc_key, counter: 0 },
        Opener { cipher: phone_key, last: 0 },
    ))
}

/// Phone side, for tests and tools.
pub fn connect(code: &str, mine: &Offer, ready: &Value) -> Option<(Sealer, Opener)> {
    let pc = ready.get("n").and_then(|v| v.as_str()).filter(|n| is_nonce(n))?;
    let master = mine.master(code, ready.get("k"), true)?;
    let (phone_key, pc_key) = link(&master, &mine.nonce, pc);
    Some((Sealer { cipher: phone_key, counter: 0 }, Opener { cipher: pc_key, last: 0 }))
}

/// Open a command the relay kept for a sleeping PC:
/// `{"type":"command","id":..,"sealed":hex(nonce12 | ciphertext)}`.
/// The result is the plain command object, id included.
pub fn open_saved_command(code: &str, sealed: &str, now_ms: i64) -> Option<Value> {
    let data = unhex(sealed)?;
    if data.len() < 12 {
        return None;
    }
    let plain = derive(&code_key(code), "saved-command")
        .decrypt(Nonce::from_slice(&data[..12]), &data[12..])
        .ok()?;
    let value: Value = serde_json::from_slice(&plain).ok()?;
    let age = now_ms - value.get("ts")?.as_i64()?;
    (-120_000..=SAVED_COMMAND_MAX_AGE_MS).contains(&age).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "ABCDEFGHJKLMNPQRSTUV";
    const PHONE: &str = "000102030405060708090a0b0c0d0e0f";

    fn pair(pc_code: &str, phone_code: &str) -> ((Sealer, Opener), (Sealer, Opener)) {
        let mine = Offer::fresh().unwrap();
        let hello = serde_json::from_str(&mine.message("secure_hello")).unwrap();
        let (ready, seal, open) = accept(pc_code, &hello).unwrap();
        assert!(!ready.contains(pc_code));
        let phone = connect(phone_code, &mine, &serde_json::from_str(&ready).unwrap()).unwrap();
        ((seal, open), phone)
    }

    fn sealed(link: &mut Sealer, text: &str) -> Vec<u8> {
        let Frame::Binary(wire) = link.seal(&Frame::Text(text.into())) else { panic!("binary") };
        wire
    }

    #[test]
    fn a_phone_without_the_key_exchange_still_gets_in() {
        let old = Offer::fixed(PHONE, [0x11; 32]);
        let (ready, _, mut open) =
            accept(CODE, &json!({"type": "secure_hello", "v": 1, "n": PHONE})).unwrap();
        let ready: Value = serde_json::from_str(&ready).unwrap();
        assert!(ready.get("k").is_none());
        let (mut seal, _) = connect(CODE, &old, &ready).unwrap();
        assert!(open.open(&sealed(&mut seal, "hi")).is_some());
    }

    #[test]
    fn a_key_that_gives_everyone_the_same_secret_is_refused() {
        for k in [json!("0".repeat(64)), json!("zz"), json!(5), json!("ab".repeat(31))] {
            assert!(accept(CODE, &json!({"v": 1, "n": PHONE, "k": k})).is_none());
        }
    }

    #[test]
    fn both_ways_and_nothing_readable_on_the_wire() {
        let (mut pc, mut phone) = pair(CODE, CODE);
        let text = Frame::Text("chrome খোলো".into());
        let sealed = phone.0.seal(&text);
        let Frame::Binary(wire) = &sealed else { panic!("binary") };
        assert!(!String::from_utf8_lossy(wire).contains("chrome"));
        assert_eq!(pc.1.open(wire), Some(text));
        let audio = Frame::Binary(vec![1, 2, 3]);
        let Frame::Binary(wire) = pc.0.seal(&audio) else { panic!("binary") };
        assert_eq!(phone.1.open(&wire), Some(audio));
    }

    #[test]
    fn wrong_code_replay_and_changes_are_refused() {
        let (mut pc, mut phone) = pair(CODE, CODE);
        let Frame::Binary(wire) = phone.0.seal(&Frame::Text("lock".into())) else { panic!() };
        let mut changed = wire.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(pc.1.open(&changed), None);
        assert!(pc.1.open(&wire).is_some());
        assert_eq!(pc.1.open(&wire), None, "the same frame twice");
        let (mut pc, mut stranger) = pair(CODE, "ABCDEFGHJKLMNPQRSTUW");
        let Frame::Binary(wire) = stranger.0.seal(&Frame::Text("lock".into())) else { panic!() };
        assert_eq!(pc.1.open(&wire), None);
    }

    /// The phone's Dart code checks these same bytes
    /// (phone-app/test/secure_link_test.dart).
    #[test]
    fn known_bytes_shared_with_the_phone() {
        let pc_nonce = "f0e0d0c0b0a090807060504030201000";
        let phone = Offer::fixed(PHONE, [0x11; 32]);
        let (mut seal, _) = connect(CODE, &phone, &json!({"n": pc_nonce})).unwrap();
        assert_eq!(
            hex(&sealed(&mut seal, "hi")),
            "5344583101000000000000003e1a792489a72d803f2231804c83feb23ffae6"
        );
        let pc = Offer::fixed(pc_nonce, [0x22; 32]);
        let ready = serde_json::from_str(&pc.message("secure_ready")).unwrap();
        let (mut seal, _) = connect(CODE, &phone, &ready).unwrap();
        assert_eq!(hex(&sealed(&mut seal, "hi")), "534458310100000000000000f37a2b5d1b7486c14b0dd7db70112e2bc2a93c");
    }

    #[test]
    fn saved_commands_expire() {
        let mut bytes = vec![7u8; 12];
        let body = json!({"id": "c9", "text": "lock", "ts": 1_000_000}).to_string();
        bytes.extend(
            derive(&code_key(CODE), "saved-command")
                .encrypt(Nonce::from_slice(&[7u8; 12]), body.as_bytes())
                .unwrap(),
        );
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(open_saved_command(CODE, &hex, 1_060_000).unwrap()["id"], "c9");
        assert!(open_saved_command(CODE, &hex, 1_000_000 + 17 * 60 * 1000).is_none());
        assert!(open_saved_command("OTHERCODE", &hex, 1_060_000).is_none());
    }
}
