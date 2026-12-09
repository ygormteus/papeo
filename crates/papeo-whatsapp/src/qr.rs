//! QR da vinculação (spec 52, R5): SVG para a tela e blocos de texto para o
//! terminal do exemplo de medição. Feito aqui, sem rede nem biblioteca na
//! interface.

use qrcodegen::{QrCode, QrCodeEcc};

/// Margem obrigatória em volta do QR (em módulos).
const QUIET: i32 = 4;

fn encode(code: &str) -> Option<QrCode> {
    QrCode::encode_text(code, QrCodeEcc::Low).ok()
}

/// SVG do QR (preto no branco, com margem), ou `None` se o texto não cabe.
pub fn svg(code: &str) -> Option<String> {
    let qr = encode(code)?;
    let n = qr.size();
    let total = n + QUIET * 2;
    let mut path = String::with_capacity((n * n) as usize * 8);
    for y in 0..n {
        for x in 0..n {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + QUIET, y + QUIET));
            }
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {total} {total}\" \
         shape-rendering=\"crispEdges\"><rect width=\"100%\" height=\"100%\" fill=\"#fff\"/>\
         <path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}

/// O QR em meios-blocos Unicode (duas linhas por linha de texto), para o
/// terminal. Claro sobre escuro funciona nos dois temas do terminal.
pub fn text(code: &str) -> Option<String> {
    let qr = encode(code)?;
    let n = qr.size();
    let dark = |x: i32, y: i32| (0..n).contains(&x) && (0..n).contains(&y) && qr.get_module(x, y);
    let mut out = String::new();
    let mut y = -QUIET;
    while y < n + QUIET {
        for x in -QUIET..n + QUIET {
            // Fundo claro: módulo escuro vira espaço.
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (false, false) => '█',
                (false, true) => '▀',
                (true, false) => '▄',
                (true, true) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_has_the_quiet_zone_and_modules() {
        let s = svg("2@abc,def,ghi,jkl").unwrap();
        assert!(s.starts_with("<svg"));
        assert!(s.contains("fill=\"#fff\""));
        // Nenhum módulo dentro da margem.
        assert!(!s.contains("M0,") && !s.contains("M3,"));
        assert!(s.contains("M4,4h1v1h-1z"), "canto do padrão de posição");
    }

    #[test]
    fn text_rows_are_square() {
        let t = text("2@abc").unwrap();
        let rows: Vec<&str> = t.lines().collect();
        let width = rows[0].chars().count();
        assert!(rows.iter().all(|r| r.chars().count() == width));
        // Duas linhas do QR por linha de texto.
        assert_eq!(rows.len(), width.div_ceil(2));
    }

    #[test]
    fn too_long_is_none() {
        assert!(svg(&"x".repeat(5000)).is_none());
    }
}
