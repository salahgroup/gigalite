use aes::Aes256;
use aes::cipher::{Block, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::ffi::{c_char, c_int, c_void};
use std::slice::from_raw_parts;
use std::sync::Mutex;

const OK: c_int = 0;
const ERR: c_int = 1;

type Ctx = *mut c_void;

#[repr(C)]
pub struct Provider {
    init: Option<extern "C" fn() -> c_int>,
    shutdown: Option<extern "C" fn()>,
    get_provider_name: extern "C" fn(Ctx) -> *const c_char,
    add_random: extern "C" fn(Ctx, *const c_void, c_int) -> c_int,
    random: extern "C" fn(Ctx, *mut c_void, c_int) -> c_int,
    hmac: extern "C" fn(Ctx, c_int, *const u8, c_int, *const u8, c_int, *const u8, c_int, *mut u8) -> c_int,
    kdf: extern "C" fn(Ctx, c_int, *const u8, c_int, *const u8, c_int, c_int, c_int, *mut u8) -> c_int,
    cipher: extern "C" fn(Ctx, c_int, *const u8, c_int, *const u8, *const u8, c_int, *mut u8) -> c_int,
    get_cipher: extern "C" fn(Ctx) -> *const c_char,
    get_key_sz: extern "C" fn(Ctx) -> c_int,
    get_iv_sz: extern "C" fn(Ctx) -> c_int,
    get_block_sz: extern "C" fn(Ctx) -> c_int,
    get_hmac_sz: extern "C" fn(Ctx, c_int) -> c_int,
    ctx_init: extern "C" fn(*mut Ctx) -> c_int,
    ctx_free: extern "C" fn(*mut Ctx) -> c_int,
    fips_status: extern "C" fn(Ctx) -> c_int,
    get_provider_version: extern "C" fn(Ctx) -> *const c_char,
    next: *mut Provider,
}

extern "C" fn name(_: Ctx) -> *const c_char {
    c"rustcrypto".as_ptr()
}
extern "C" fn version(_: Ctx) -> *const c_char {
    c"1".as_ptr()
}
extern "C" fn add_random(_: Ctx, _: *const c_void, _: c_int) -> c_int {
    OK
}
extern "C" fn random(_: Ctx, buf: *mut c_void, len: c_int) -> c_int {
    if buf.is_null() || len < 0 {
        return ERR;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(buf.cast::<u8>(), len as usize) };
    if getrandom::fill(out).is_ok() { OK } else { ERR }
}

unsafe fn bytes<'a>(p: *const u8, n: c_int) -> &'a [u8] {
    if p.is_null() || n <= 0 { &[] } else { unsafe { from_raw_parts(p, n as usize) } }
}

fn mac<M: Mac + KeyInit>(key: &[u8], a: &[u8], b: &[u8], out: *mut u8) -> c_int {
    let Ok(mut m) = <M as KeyInit>::new_from_slice(key) else { return ERR };
    m.update(a);
    m.update(b);
    let tag = m.finalize().into_bytes();
    unsafe { std::ptr::copy_nonoverlapping(tag.as_ptr(), out, tag.len()) };
    OK
}

extern "C" fn hmac_fn(_: Ctx, alg: c_int, k: *const u8, kn: c_int, a: *const u8, an: c_int, b: *const u8, bn: c_int, out: *mut u8) -> c_int {
    if a.is_null() || out.is_null() {
        return ERR;
    }
    let (k, a, b) = unsafe { (bytes(k, kn), bytes(a, an), bytes(b, bn)) };
    match alg {
        0 => mac::<Hmac<Sha1>>(k, a, b, out),
        1 => mac::<Hmac<Sha256>>(k, a, b, out),
        2 => mac::<Hmac<Sha512>>(k, a, b, out),
        _ => ERR,
    }
}

struct Derived {
    id: [u8; 32],
    key: Vec<u8>,
}
impl Drop for Derived {
    fn drop(&mut self) {
        self.key.iter_mut().for_each(|b| unsafe { std::ptr::write_volatile(b, 0) });
    }
}
static DERIVED: Mutex<Vec<Derived>> = Mutex::new(Vec::new());
const KEPT: usize = 8;
pub fn forget() {
    DERIVED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
fn identity(alg: c_int, p: &[u8], s: &[u8], rounds: u32, n: usize) -> [u8; 32] {
    let mut h = Sha256::new();
    for x in [alg as u64, rounds as u64, n as u64, p.len() as u64, s.len() as u64] {
        h.update(x.to_le_bytes());
    }
    h.update(p);
    h.update(s);
    h.finalize().into()
}

extern "C" fn kdf(_: Ctx, alg: c_int, p: *const u8, pn: c_int, s: *const u8, sn: c_int, rounds: c_int, kn: c_int, key: *mut u8) -> c_int {
    if key.is_null() || kn <= 0 || rounds <= 0 {
        return ERR;
    }
    let (p, s, out) = unsafe { (bytes(p, pn), bytes(s, sn), std::slice::from_raw_parts_mut(key, kn as usize)) };
    let r = rounds as u32;
    let id = identity(alg, p, s, r, out.len());
    let mut kept = DERIVED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = kept.iter().find(|d| d.id == id) {
        out.copy_from_slice(&d.key);
        return OK;
    }
    match alg {
        0 => pbkdf2::pbkdf2_hmac::<Sha1>(p, s, r, out),
        1 => pbkdf2::pbkdf2_hmac::<Sha256>(p, s, r, out),
        2 => pbkdf2::pbkdf2_hmac::<Sha512>(p, s, r, out),
        _ => return ERR,
    }
    if r > 1000 {
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push(Derived { id, key: out.to_vec() });
    }
    OK
}

extern "C" fn cipher(_: Ctx, mode: c_int, key: *const u8, kn: c_int, iv: *const u8, input: *const u8, n: c_int, out: *mut u8) -> c_int {
    if n < 0 || n % 16 != 0 || kn != 32 || key.is_null() || iv.is_null() {
        return ERR;
    }
    if n == 0 {
        return OK;
    }
    let (key, iv, blocks) = unsafe {
        std::ptr::copy(input, out, n as usize);
        (from_raw_parts(key, 32), from_raw_parts(iv, 16), std::slice::from_raw_parts_mut(out.cast::<Block<Aes256>>(), n as usize / 16))
    };
    if mode == 1 {
        let Ok(mut c) = cbc::Encryptor::<Aes256>::new_from_slices(key, iv) else { return ERR };
        c.encrypt_blocks(blocks);
    } else {
        let Ok(mut c) = cbc::Decryptor::<Aes256>::new_from_slices(key, iv) else { return ERR };
        c.decrypt_blocks(blocks);
    }
    OK
}

extern "C" fn cipher_name(_: Ctx) -> *const c_char {
    c"aes-256-cbc".as_ptr()
}
extern "C" fn key_sz(_: Ctx) -> c_int {
    32
}
extern "C" fn block_sz(_: Ctx) -> c_int {
    16
}
extern "C" fn hmac_sz(_: Ctx, alg: c_int) -> c_int {
    match alg {
        0 => 20,
        1 => 32,
        2 => 64,
        _ => 0,
    }
}
extern "C" fn ctx_ok(_: *mut Ctx) -> c_int {
    OK
}
extern "C" fn fips(_: Ctx) -> c_int {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gigalite_crypto_setup(p: *mut Provider) -> c_int {
    if p.is_null() {
        return ERR;
    }
    unsafe {
        let next = (*p).next;
        p.write(Provider {
            init: None,
            shutdown: None,
            get_provider_name: name,
            add_random,
            random,
            hmac: hmac_fn,
            kdf,
            cipher,
            get_cipher: cipher_name,
            get_key_sz: key_sz,
            get_iv_sz: block_sz,
            get_block_sz: block_sz,
            get_hmac_sz: hmac_sz,
            ctx_init: ctx_ok,
            ctx_free: ctx_ok,
            fips_status: fips,
            get_provider_version: version,
            next,
        });
    }
    OK
}
