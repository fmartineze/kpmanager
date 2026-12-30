//! Lee un QR de TOTP de lo que hay en pantalla. La captura vive solo en memoria: nunca pasa por el
//! portapapeles ni por el disco, porque el QR **es** el secreto.

use serde::Serialize;
use zeroize::Zeroizing;

use crate::edit::{check_totp_uri, parse_totp};
use crate::error::{AppError, Result};

/// Lo que se enseña para elegir y confirmar: nunca la semilla.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedOtp {
    issuer: String,
    account: String,
    /// Código actual, para compararlo con el que pida el servicio.
    code: String,
}

/// Textos de los QR presentes en una imagen en grises. Si no hay ninguno se prueba en negativo
/// (webs con tema oscuro).
pub fn decode(width: usize, height: usize, gray: &[u8]) -> Vec<Zeroizing<String>> {
    for invert in [false, true] {
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
            let p = gray[y * width + x];
            if invert { 255 - p } else { p }
        });
        let mut found: Vec<Zeroizing<String>> = Vec::new();
        for grid in image.detect_grids() {
            if let Ok((_, text)) = grid.decode() {
                let text = Zeroizing::new(text);
                if !found.contains(&text) {
                    found.push(text);
                }
            }
        }
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn describe(uri: &str) -> Option<ScannedOtp> {
    let totp = parse_totp(uri).ok()?;
    let label = percent_decode(&totp.label);
    let (prefix, account) = match label.split_once(':') {
        Some((i, a)) => (i.trim().to_owned(), a.trim().to_owned()),
        None => (String::new(), label.trim().to_owned()),
    };
    let code = totp.value_now().ok()?.code.clone();
    Some(ScannedOtp { issuer: totp.issuer.clone().unwrap_or(prefix), account, code })
}

/// Separa los QR de TOTP utilizables del resto, explicando por qué si no queda ninguno.
pub fn pick_totp(texts: Vec<Zeroizing<String>>) -> Result<(Vec<Zeroizing<String>>, Vec<ScannedOtp>)> {
    if texts.is_empty() {
        return Err(AppError::msg("qrNotFound"));
    }
    let mut uris = Vec::new();
    let mut views = Vec::new();
    for text in &texts {
        if check_totp_uri(text).is_ok() {
            if let Some(view) = describe(text) {
                uris.push(text.clone());
                views.push(view);
            }
        }
    }
    if uris.is_empty() {
        let starts = |p: &str| texts.iter().any(|t| t.starts_with(p));
        return Err(AppError::msg(if starts("otpauth-migration:") {
            "qrMigration"
        } else if starts("otpauth://hotp/") {
            "qrHotp"
        } else {
            "qrNotTotp"
        }));
    }
    Ok((uris, views))
}

/// Captura todos los monitores, en grises.
#[cfg(windows)]
fn capture() -> Result<(usize, usize, Zeroizing<Vec<u8>>)> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };
    let failed = || AppError::msg("qrCapture");

    // SAFETY: llamadas GDI con los objetos que se crean aquí; todos se liberan antes de salir.
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if w <= 0 || h <= 0 || w > 32_768 || h > 32_768 {
            return Err(failed());
        }
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let previous = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
        SelectObject(memory, previous);

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // de arriba abajo
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = Zeroizing::new(vec![0u8; w as usize * h as usize * 4]);
        let lines = GetDIBits(memory, bitmap, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);

        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        if copied.is_err() || lines != h {
            return Err(failed());
        }
        let gray = bgra
            .chunks_exact(4)
            .map(|p| ((p[2] as u32 * 299 + p[1] as u32 * 587 + p[0] as u32 * 114) / 1000) as u8)
            .collect();
        Ok((w as usize, h as usize, Zeroizing::new(gray)))
    }
}

#[cfg(not(windows))]
fn capture() -> Result<(usize, usize, Zeroizing<Vec<u8>>)> {
    Err(AppError::msg("qrCapture"))
}

pub fn scan_screen() -> Result<(Vec<Zeroizing<String>>, Vec<ScannedOtp>)> {
    let (w, h, gray) = capture()?;
    pick_totp(decode(w, h, &gray))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URI: &str = "otpauth://totp/Acme%20Corp:ana%40x.test?secret=JBSWY3DPEHPK3PXP&period=30&digits=6";

    /// Una «pantalla» gris con los QR dados uno al lado de otro.
    fn screen(texts: &[&str], inverted: bool) -> (usize, usize, Vec<u8>) {
        let (w, h) = (1200, 600);
        let mut img = vec![if inverted { 0 } else { 255 }; w * h];
        for (n, text) in texts.iter().enumerate() {
            let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
            let side = code.width();
            let colors = code.to_colors();
            let (ox, oy, scale) = (60 + n * 560, 80, 6);
            for y in 0..side * scale {
                for x in 0..side * scale {
                    let dark = colors[(y / scale) * side + x / scale] == qrcode::Color::Dark;
                    img[(oy + y) * w + ox + x] = if dark != inverted { 0 } else { 255 };
                }
            }
        }
        (w, h, img)
    }

    #[test]
    fn reads_a_totp_code_and_describes_it_without_the_secret() {
        for inverted in [false, true] {
            let (w, h, img) = screen(&[URI], inverted);
            let (uris, views) = pick_totp(decode(w, h, &img)).unwrap();
            assert_eq!(uris[0].as_str(), URI);
            assert_eq!((views[0].issuer.as_str(), views[0].account.as_str()), ("Acme Corp", "ana@x.test"));
            assert_eq!(views[0].code.len(), 6);
            assert!(!serde_json::to_string(&views).unwrap().contains("JBSWY3DP"));
        }
    }

    #[test]
    fn a_code_without_digits_has_six() {
        for (uri, digits) in [
            ("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP", 6),
            ("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&digits=8", 8),
        ] {
            let (w, h, img) = screen(&[uri], false);
            assert_eq!(pick_totp(decode(w, h, &img)).unwrap().1[0].code.len(), digits, "{uri}");
        }
    }

    #[test]
    fn several_codes_and_unusable_ones() {
        let other = "otpauth://totp/Otro:bob?secret=GEZDGNBVGY3TQOJQ";
        let (w, h, img) = screen(&[URI, other], false);
        assert_eq!(pick_totp(decode(w, h, &img)).unwrap().0.len(), 2);

        for (text, code) in [
            ("https://example.com", "qrNotTotp"),
            ("otpauth-migration://offline?data=abc", "qrMigration"),
            ("otpauth://hotp/a?secret=JBSWY3DPEHPK3PXP&counter=1", "qrHotp"),
            ("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&period=0", "qrNotTotp"),
        ] {
            let (w, h, img) = screen(&[text], false);
            assert!(matches!(pick_totp(decode(w, h, &img)), Err(AppError::Msg { code: c, .. }) if c == code), "{text}");
        }
        assert!(matches!(pick_totp(decode(100, 100, &[255; 10_000])), Err(AppError::Msg { code: "qrNotFound", .. })));
    }

    /// Captura de verdad (necesita una sesión con pantalla): `cargo test -- --ignored captures`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn captures_the_whole_desktop() {
        let (w, h, gray) = capture().unwrap();
        println!("capturado {w}x{h}");
        assert_eq!(gray.len(), w * h);
        assert!(gray.iter().any(|&p| p != gray[0]), "imagen de un solo color");
    }
}
