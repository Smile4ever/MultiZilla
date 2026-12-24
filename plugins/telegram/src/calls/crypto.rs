//! The encryption of a call's signaling, as tgcalls does it (`EncryptedConnection`,
//! `CryptoHelper`): MTProto 2.0's scheme with the call's 256-byte key, AES-256 in CTR mode.
//!
//! A packet is `msg_key (16) || AES-CTR(plain)`, where `msg_key` is bytes 8..24 of
//! `SHA-256(key[88+x .. 88+x+32] || plain)` and the AES key and IV come from `msg_key` and the
//! key at offset `x` (128 for signaling, plus 8 on the receiving side of the caller and on the
//! sending side of the one called: the two directions use different parts of the key).
//! `plain` starts with a 4-byte sequence number (big endian), whose low 30 bits count the
//! packets and protect against replays.
//!
//! Two framings sit on top (the call's library version picks one):
//! - "raw" (7.0.0, and 12.0.0 and up): one message per packet, `seq || message`.
//! - "acked" (8.0.0 and 9.0.0): messages that need an acknowledgement, resent until the other
//!   side acknowledges them, with the acknowledgements in the same packets
//!   (`prepareForSendingRawMessage`, `handleIncomingRawPacket`).

use aes::cipher::{KeyIvInit, StreamCipher};
use sha2::{Digest, Sha256};

type Aes256Ctr = ctr::Ctr128BE<aes::Aes256>;

const SINGLE_MESSAGE_PACKET_BIT: u32 = 1 << 31;
const MESSAGE_REQUIRES_ACK_BIT: u32 = 1 << 30;
const MAX_ALLOWED_COUNTER: u32 = !SINGLE_MESSAGE_PACKET_BIT & !MESSAGE_REQUIRES_ACK_BIT;
const ACK_SERIALIZED_SIZE: usize = 5;
const NOT_ACKED_MESSAGES_LIMIT: usize = 64 * 1024;
const MAX_INCOMING_PACKET_SIZE: usize = 128 * 1024;
const KEEP_INCOMING_COUNTERS: u32 = 64;
const MAX_SIGNALING_PACKET_SIZE: usize = 16 * 1024;

/// Why the connection wants a packet of its own sent ([`Crypto::service`]).
pub const CAUSE_ACKS: i32 = 1;
pub const CAUSE_RESEND: i32 = 2;

const ACK_ID: u8 = 0xFF;
const EMPTY_ID: u8 = 0xFE;
const CUSTOM_ID: u8 = 127;

// signaling: don't resend sooner than this, even with a packet to go along with
const MIN_DELAY_BEFORE_RESEND_MS: i64 = 3000;
// signaling: resend anyway after this, in a packet of its own (acks too)
const MAX_DELAY_BEFORE_RESEND_MS: u64 = 5000;
const MAX_DELAY_BEFORE_ACK_RESEND_MS: u64 = 5000;

fn counter_of(seq: u32) -> u32 {
    seq & !SINGLE_MESSAGE_PACKET_BIT & !MESSAGE_REQUIRES_ACK_BIT
}

fn read_seq(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// `PrepareAesKeyIv`: the AES key and IV of a packet.
fn aes_key_iv(key: &[u8; 256], msg_key: &[u8], x: usize) -> ([u8; 32], [u8; 16]) {
    let a = sha256(&[&msg_key[..16], &key[x..x + 36]]);
    let b = sha256(&[&key[40 + x..40 + x + 36], &msg_key[..16]]);
    let mut k = [0u8; 32];
    k[..8].copy_from_slice(&a[..8]);
    k[8..24].copy_from_slice(&b[8..24]);
    k[24..].copy_from_slice(&a[24..32]);
    let mut iv = [0u8; 16];
    iv[..4].copy_from_slice(&b[..4]);
    iv[4..12].copy_from_slice(&a[8..16]);
    iv[12..].copy_from_slice(&b[24..28]);
    (k, iv)
}

fn ctr(key: [u8; 32], iv: [u8; 16], data: &mut [u8]) {
    let mut c = Aes256Ctr::new_from_slices(&key, &iv).expect("AES-256-CTR key and IV sizes");
    c.apply_keystream(data);
}

/// One side of a call's signaling encryption.
pub struct Crypto {
    key: Box<[u8; 256]>,
    outgoing: bool,
    counter: u32,
    largest_incoming: Vec<u32>,
    acks_to_send: Vec<u32>,
    acks_sent: Vec<u32>,
    /// sent messages that need an acknowledgement: (the message with its seq, when it was last sent, ms)
    not_acked: Vec<(Vec<u8>, i64)>,
    resend_timer: bool,
    acks_timer: bool,
    /// what the connection asks for (`requestSendService`): call [`Crypto::service`] with the
    /// cause after this many milliseconds
    pub wants: Vec<(u64, i32)>,
    /// milliseconds since the start, for the resend delays (a clock the tests can set)
    pub now_ms: fn() -> i64,
}

fn clock_ms() -> i64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

impl Crypto {
    /// `outgoing`: we made the call (TDLib's `is_outgoing`).
    pub fn new(key: &[u8], outgoing: bool) -> Option<Crypto> {
        let key: [u8; 256] = key.try_into().ok()?;
        Some(Crypto {
            key: Box::new(key),
            outgoing,
            counter: 0,
            largest_incoming: Vec::new(),
            acks_to_send: Vec::new(),
            acks_sent: Vec::new(),
            not_acked: Vec::new(),
            resend_timer: false,
            acks_timer: false,
            wants: Vec::new(),
            now_ms: clock_ms,
        })
    }

    fn encrypt_prepared(&self, plain: &[u8]) -> Vec<u8> {
        let x = if self.outgoing { 0 } else { 8 } + 128;
        let large = sha256(&[&self.key[88 + x..88 + x + 32], plain]);
        let mut out = Vec::with_capacity(16 + plain.len());
        out.extend_from_slice(&large[8..24]);
        out.extend_from_slice(plain);
        let (k, iv) = aes_key_iv(&self.key, &large[8..24], x);
        ctr(k, iv, &mut out[16..]);
        out
    }

    /// The plain text of a packet, its seq included, if it is genuine and new.
    fn decrypt(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if packet.len() < 21 || packet.len() > MAX_INCOMING_PACKET_SIZE {
            return None;
        }
        let x = if self.outgoing { 8 } else { 0 } + 128;
        let (msg_key, data) = packet.split_at(16);
        let (k, iv) = aes_key_iv(&self.key, msg_key, x);
        let mut plain = data.to_vec();
        ctr(k, iv, &mut plain);
        let large = sha256(&[&self.key[88 + x..88 + x + 32], &plain]);
        // constant time, as tgcalls compares
        let diff = large[8..24].iter().zip(msg_key).fold(0u8, |d, (a, b)| d | (a ^ b));
        if diff != 0 {
            return None;
        }
        if !self.register_incoming(counter_of(read_seq(&plain))) {
            return None;
        }
        Some(plain)
    }

    // ------------------------------------------------------------ "raw": one message per packet

    /// `encryptRawPacket`
    pub fn encrypt_raw(&mut self, data: &[u8]) -> Vec<u8> {
        self.counter += 1;
        let mut plain = Vec::with_capacity(4 + data.len());
        plain.extend_from_slice(&self.counter.to_be_bytes());
        plain.extend_from_slice(data);
        self.encrypt_prepared(&plain)
    }

    /// `decryptRawPacket`
    pub fn decrypt_raw(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        self.decrypt(packet).map(|p| p[4..].to_vec())
    }

    // ------------------------------------------------------------ "acked": acknowledged messages

    /// `prepareForSendingRawMessage(message, true)`: the packet to send now, if any.
    pub fn send_acked(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        let seq = self.next_seq(true, false)?;
        let mut serialized = Vec::with_capacity(9 + message.len());
        serialized.extend_from_slice(&seq.to_be_bytes());
        serialized.push(CUSTOM_ID);
        serialized.extend_from_slice(&(message.len() as u32).to_be_bytes());
        serialized.extend_from_slice(message);
        if !self.enough_space(&serialized, 0) {
            log::warn!("call signaling: message too large ({} bytes)", serialized.len());
            return None;
        }
        let copy = serialized.clone();
        let enqueued = !self.not_acked.is_empty();
        if !enqueued {
            self.append_additional(&mut serialized);
        }
        self.not_acked.push((copy, (self.now_ms)()));
        if !enqueued {
            return Some(self.encrypt_prepared(&serialized));
        }
        // everything not yet acknowledged goes again, in order, in one packet
        for m in &mut self.not_acked {
            m.1 = 0;
        }
        self.service(0)
    }

    /// `prepareForSendingService`: a packet of acknowledgements and resent messages.
    pub fn service(&mut self, cause: i32) -> Option<Vec<u8>> {
        if cause == CAUSE_ACKS {
            self.acks_timer = false;
        } else if cause == CAUSE_RESEND {
            self.resend_timer = false;
        }
        if !self.have_additional() {
            return None;
        }
        let seq = self.next_seq(false, false)?;
        let mut serialized = seq.to_be_bytes().to_vec();
        serialized.push(EMPTY_ID);
        self.append_additional(&mut serialized);
        Some(self.encrypt_prepared(&serialized))
    }

    /// `handleIncomingRawPacket`: the messages of a packet.
    pub fn receive_acked(&mut self, packet: &[u8]) -> Option<Vec<Vec<u8>>> {
        let plain = self.decrypt(packet)?;
        self.process(&plain)
    }

    fn have_additional(&self) -> bool {
        !self.not_acked.is_empty() || !self.acks_to_send.is_empty()
    }

    fn next_seq(&mut self, requires_ack: bool, single: bool) -> Option<u32> {
        if requires_ack && self.not_acked.len() >= NOT_ACKED_MESSAGES_LIMIT {
            log::warn!("call signaling: too many messages not acknowledged");
            return None;
        }
        if self.counter == MAX_ALLOWED_COUNTER {
            return None;
        }
        self.counter += 1;
        Some(self.counter | if single { SINGLE_MESSAGE_PACKET_BIT } else { 0 } | if requires_ack { MESSAGE_REQUIRES_ACK_BIT } else { 0 })
    }

    fn enough_space(&self, buf: &[u8], amount: usize) -> bool {
        amount < MAX_SIGNALING_PACKET_SIZE && 16 + buf.len() + amount <= MAX_SIGNALING_PACKET_SIZE
    }

    fn append_additional(&mut self, buf: &mut Vec<u8>) {
        // acknowledgements first
        let mut n = 0;
        while n < self.acks_to_send.len() && self.enough_space(buf, ACK_SERIALIZED_SIZE) {
            buf.extend_from_slice(&self.acks_to_send[n].to_be_bytes());
            buf.push(ACK_ID);
            n += 1;
        }
        self.acks_to_send.drain(..n);
        if self.not_acked.is_empty() {
            return;
        }
        let now = (self.now_ms)();
        for i in 0..self.not_acked.len() {
            let sent = self.not_acked[i].1;
            let when = if sent != 0 { sent + MIN_DELAY_BEFORE_RESEND_MS } else { 0 };
            if when > now {
                break;
            }
            let len = self.not_acked[i].0.len();
            if !self.enough_space(buf, len) {
                break;
            }
            buf.extend_from_slice(&self.not_acked[i].0);
            self.not_acked[i].1 = now;
        }
        if !self.resend_timer {
            self.resend_timer = true;
            self.wants.push((MAX_DELAY_BEFORE_RESEND_MS, CAUSE_RESEND));
        }
    }

    fn register_incoming(&mut self, counter: u32) -> bool {
        let list = &mut self.largest_incoming;
        let position = list.partition_point(|&c| c < counter);
        let largest = list.last().copied().unwrap_or(0);
        if list.get(position) == Some(&counter) {
            return false; // had it
        }
        if counter as u64 + KEEP_INCOMING_COUNTERS as u64 <= largest as u64 {
            return false; // too old
        }
        let erase = list.iter().position(|&c| c as u64 + KEEP_INCOMING_COUNTERS as u64 > counter as u64).unwrap_or(list.len());
        list.drain(..erase);
        list.insert(position - erase, counter);
        true
    }

    fn register_sent_ack(&mut self, counter: u32, first_in_packet: bool) -> bool {
        let list = &mut self.acks_sent;
        let position = list.partition_point(|&c| c < counter);
        let already = list.get(position) == Some(&counter);
        if first_in_packet {
            list.drain(..position);
            if !already {
                list.insert(0, counter);
            }
        } else if !already {
            list.insert(position, counter);
        }
        !already
    }

    fn ack_mine(&mut self, seq: u32) {
        if let Some(i) = self.not_acked.iter().position(|(m, _)| read_seq(m) == seq) {
            self.not_acked.remove(i);
        }
    }

    fn ack_later(&mut self, seq: u32) {
        if !self.acks_to_send.contains(&seq) {
            self.acks_to_send.push(seq);
        }
    }

    /// `processRawPacket`
    fn process(&mut self, full: &[u8]) -> Option<Vec<Vec<u8>>> {
        let packet_seq = read_seq(full);
        let packet_counter = counter_of(packet_seq);
        let mut seq = packet_seq;
        let mut additional = false;
        let mut first_requiring_ack = true;
        let mut new_requiring_ack = false;
        let mut out = Vec::new();
        let mut r = &full[4..];
        loop {
            let ty = *r.first()?;
            let single = seq & SINGLE_MESSAGE_PACKET_BIT != 0;
            if single && additional {
                return None;
            }
            match ty {
                EMPTY_ID => {
                    if additional {
                        return None;
                    }
                    r = &r[1..];
                }
                ACK_ID => {
                    if !additional {
                        return None;
                    }
                    self.ack_mine(seq);
                    r = &r[1..];
                }
                CUSTOM_ID => {
                    if r.len() < 5 {
                        return None;
                    }
                    let len = read_seq(&r[1..5]) as usize;
                    if len > 1024 * 1024 || r.len() < 5 + len {
                        return None;
                    }
                    let message = r[5..5 + len].to_vec();
                    r = &r[5 + len..];
                    let counter = counter_of(seq);
                    let requires_ack = seq & MESSAGE_REQUIRES_ACK_BIT != 0;
                    let skip = if requires_ack {
                        !self.register_sent_ack(counter, first_requiring_ack)
                    } else {
                        additional && (counter > packet_counter || !self.register_incoming(counter))
                    };
                    if requires_ack {
                        first_requiring_ack = false;
                        if !skip {
                            new_requiring_ack = true;
                        }
                        self.ack_later(seq);
                    }
                    if !skip {
                        out.push(message);
                    }
                }
                _ => return None,
            }
            if r.is_empty() {
                break;
            }
            if single || r.len() < 5 {
                return None;
            }
            seq = read_seq(r);
            r = &r[4..];
            additional = true;
        }
        if !self.acks_to_send.is_empty() {
            if new_requiring_ack {
                self.wants.push((0, 0));
            } else if !self.acks_timer {
                self.acks_timer = true;
                self.wants.push((MAX_DELAY_BEFORE_ACK_RESEND_MS, CAUSE_ACKS));
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Vec<u8> {
        (0..256).map(|i| (i * 7 + 3) as u8).collect()
    }

    #[test]
    fn raw_both_ways() {
        let mut caller = Crypto::new(&key(), true).unwrap();
        let mut called = Crypto::new(&key(), false).unwrap();
        let p = caller.encrypt_raw(b"{\"@type\":\"InitialSetup\"}");
        assert_eq!(called.decrypt_raw(&p).unwrap(), b"{\"@type\":\"InitialSetup\"}");
        // a replay is refused
        assert!(called.decrypt_raw(&p).is_none());
        let back = called.encrypt_raw(b"hello");
        assert_eq!(caller.decrypt_raw(&back).unwrap(), b"hello");
        // the directions use different keys: our own packet doesn't decrypt as theirs
        let mine = caller.encrypt_raw(b"x");
        assert!(caller.decrypt_raw(&mine).is_none());
        // tampering is noticed
        let mut bad = caller.encrypt_raw(b"tamper");
        let n = bad.len() - 1;
        bad[n] ^= 1;
        assert!(called.decrypt_raw(&bad).is_none());
    }

    #[test]
    fn known_layout() {
        // the msg_key is the middle of SHA-256 over the key's slice and the plain text
        let k = key();
        let mut c = Crypto::new(&k, true).unwrap();
        let p = c.encrypt_raw(b"abc");
        let x = 128;
        let mut plain = 1u32.to_be_bytes().to_vec();
        plain.extend_from_slice(b"abc");
        let large = sha256(&[&k[88 + x..88 + x + 32], &plain]);
        assert_eq!(&p[..16], &large[8..24]);
        assert_eq!(p.len(), 16 + 4 + 3);
    }

    #[test]
    fn acked_messages_and_acks() {
        let mut a = Crypto::new(&key(), true).unwrap();
        let mut b = Crypto::new(&key(), false).unwrap();
        let p1 = a.send_acked(b"one").unwrap();
        assert_eq!(b.receive_acked(&p1).unwrap(), vec![b"one".to_vec()]);
        // b owes an ack and asks to send it at once
        assert_eq!(b.wants.drain(..).collect::<Vec<_>>(), vec![(0, 0)]);
        let ack = b.service(0).unwrap();
        assert!(a.receive_acked(&ack).unwrap().is_empty());
        assert!(a.not_acked.is_empty());
        // a message b sends carries no more acks; a second copy of p1 is ignored
        assert!(b.receive_acked(&p1).is_none());
    }

    #[test]
    fn unacked_messages_are_resent_together() {
        let mut a = Crypto::new(&key(), true).unwrap();
        let mut b = Crypto::new(&key(), false).unwrap();
        let _lost = a.send_acked(b"one").unwrap();
        // the second goes with the first again (the first was never acknowledged)
        let p2 = a.send_acked(b"two").unwrap();
        assert_eq!(b.receive_acked(&p2).unwrap(), vec![b"one".to_vec(), b"two".to_vec()]);
        // and b's ack packet acknowledges both
        let ack = b.service(0).unwrap();
        a.receive_acked(&ack).unwrap();
        assert!(a.not_acked.is_empty());
    }

    #[test]
    fn incoming_counters_window() {
        let mut c = Crypto::new(&key(), true).unwrap();
        assert!(c.register_incoming(5));
        assert!(!c.register_incoming(5));
        assert!(c.register_incoming(3));
        assert!(c.register_incoming(200));
        assert!(!c.register_incoming(100)); // too old now
        assert!(c.register_incoming(150));
    }
}
