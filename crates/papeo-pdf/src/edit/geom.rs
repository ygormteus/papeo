//! Da tela (pontos, origem no topo, como o `hayro` desenha a página) para o
//! espaço do PDF.

use super::Point;

/// Matriz afim do PDF `[a b c d e f]`: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matrix(pub [f64; 6]);

impl Matrix {
    pub(crate) fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// Só a parte linear (vetores).
    pub(crate) fn apply_vec(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, ..] = self.0;
        (a * x + c * y, b * x + d * y)
    }

    pub(crate) fn inverse(&self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Some(Matrix([
            ia,
            ib,
            ic,
            id,
            -(ia * e + ic * f),
            -(ib * e + id * f),
        ]))
    }
}

/// Conversão de uma página: tela → PDF.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageSpace {
    to_pdf: Matrix,
    to_display: Matrix,
}

impl PageSpace {
    /// `to_display` é a transformação inicial do `hayro` (PDF → tela).
    pub(crate) fn new(to_display: [f64; 6]) -> Option<PageSpace> {
        Some(PageSpace {
            to_pdf: Matrix(to_display).inverse()?,
            to_display: Matrix(to_display),
        })
    }

    /// A mesma página com `q` quartos de volta a mais no sentido horário;
    /// `size` é o tamanho na tela antes do giro.
    pub(crate) fn turned(&self, size: (f32, f32), q: u8) -> Option<PageSpace> {
        let mut m = self.to_display.0;
        let (mut w, mut h) = (f64::from(size.0), f64::from(size.1));
        for _ in 0..q % 4 {
            // Tela (x, y) → (h - y, x): o canto de cima à esquerda vai para
            // cima à direita.
            let [a, b, c, d, e, f] = m;
            m = [-b, a, -d, c, h - f, e];
            (w, h) = (h, w);
        }
        PageSpace::new(m)
    }

    /// Do PDF para a tela.
    pub(crate) fn display(&self) -> Matrix {
        self.to_display
    }

    pub(crate) fn point(&self, p: Point) -> (f64, f64) {
        self.to_pdf.apply(f64::from(p.x), f64::from(p.y))
    }

    /// Direção "para a direita" da tela, em unidades do PDF.
    pub(crate) fn right(&self) -> (f64, f64) {
        self.to_pdf.apply_vec(1.0, 0.0)
    }

    /// Direção "para cima" da tela, em unidades do PDF.
    pub(crate) fn up(&self) -> (f64, f64) {
        self.to_pdf.apply_vec(0.0, -1.0)
    }

    /// Matriz de texto/aparência que deixa o conteúdo de pé na tela, com a
    /// origem em `origin` (já no espaço do PDF).
    pub(crate) fn upright(&self, origin: (f64, f64)) -> Matrix {
        let (r, u) = (self.right(), self.up());
        Matrix([r.0, r.1, u.0, u.1, origin.0, origin.1])
    }
}

/// Menor retângulo `[x0 y0 x1 y1]` que contém os pontos, aumentado de `pad`.
pub(crate) fn bbox(points: &[(f64, f64)], pad: f64) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(x, y) in points {
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_round_trips() {
        let m = Matrix([0.0, 1.0, -1.0, 0.0, 300.0, 10.0]);
        let inv = m.inverse().unwrap();
        let (x, y) = m.apply(12.0, 34.0);
        let (bx, by) = inv.apply(x, y);
        assert!((bx - 12.0).abs() < 1e-9 && (by - 34.0).abs() < 1e-9);
        assert!(Matrix([0.0; 6]).inverse().is_none());
    }

    #[test]
    fn unrotated_page_flips_y() {
        // Página 200x300 sem giro: tela (x, y) → PDF (x, 300 - y).
        let s = PageSpace::new([1.0, 0.0, 0.0, -1.0, 0.0, 300.0]).unwrap();
        assert_eq!(s.point(Point { x: 10.0, y: 20.0 }), (10.0, 280.0));
        assert_eq!(s.right(), (1.0, 0.0));
        assert_eq!(s.up(), (0.0, 1.0));
    }

    #[test]
    fn turned_quarter_moves_top_left_to_top_right() {
        let s = PageSpace::new([1.0, 0.0, 0.0, -1.0, 0.0, 300.0]).unwrap();
        let t = s.turned((200.0, 300.0), 1).unwrap();
        // PDF (0, 300) é o canto de cima à esquerda; girada, a tela tem
        // 300 x 200 e ele fica em cima à direita.
        assert_eq!(t.display().apply(0.0, 300.0), (300.0, 0.0));
        let back = s.turned((200.0, 300.0), 4).unwrap();
        assert_eq!(back.display(), s.display());
    }
}
