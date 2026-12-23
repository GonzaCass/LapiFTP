//! Contraseñas cifradas con DPAPI: solo las puede leer esta cuenta de Windows en esta PC.
use base64::{engine::general_purpose::STANDARD, Engine};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
};

fn run(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let null = std::ptr::null_mut();
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), null, std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), null, std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 { return None; }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(result)
    }
}

pub fn seal(text: &str) -> Option<String> { run(text.as_bytes(), true).map(|b| STANDARD.encode(b)) }
pub fn open(sealed: &str) -> Option<String> { String::from_utf8(run(&STANDARD.decode(sealed).ok()?, false)?).ok() }

#[cfg(test)]
mod tests {
    #[test]
    fn round_trip() {
        let sealed = super::seal("clavé de prueba").unwrap();
        assert!(!sealed.contains("prueba"));
        assert_eq!(super::open(&sealed).as_deref(), Some("clavé de prueba"));
        assert_eq!(super::open("bm8="), None);
    }
}
