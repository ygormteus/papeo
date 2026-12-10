//! Corte do áudio em trechos que cabem na janela de 30 s do Whisper.
//!
//! Janelas fixas perdem a frase que cai na emenda (spec 58, "Teste feito
//! antes"): o corte vai para o trecho mais quieto dos últimos 10 s.

use crate::RATE;

/// Trecho mais longo, em amostras (2 s de folga na janela do modelo).
const MAX: usize = 28 * RATE;
/// Onde o corte é procurado: os últimos 10 s do trecho.
const BACK: usize = 10 * RATE;
/// Janela de 0,3 s em que a energia é medida.
const WINDOW: usize = RATE * 3 / 10;

/// Trechos `(começo, fim)` que cobrem `pcm` inteiro, em ordem, cada um com
/// até 28 s.
pub fn split(pcm: &[f32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while pcm.len() - from > MAX {
        let (lo, hi) = (from + MAX - BACK, from + MAX);
        let mut best = (f64::MAX, hi);
        let mut at = lo;
        while at + WINDOW <= hi {
            let energy: f64 = pcm[at..at + WINDOW]
                .iter()
                .map(|x| f64::from(*x) * f64::from(*x))
                .sum();
            if energy < best.0 {
                best = (energy, at + WINDOW / 2);
            }
            at += WINDOW / 3;
        }
        out.push((from, best.1));
        from = best.1;
    }
    out.push((from, pcm.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize) -> Vec<f32> {
        // Gerador simples e fixo: "fala" sem trecho quieto.
        let mut x = 0x2545_F491u32;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) - 0.5
            })
            .collect()
    }

    #[test]
    fn short_audio_is_one_chunk() {
        assert_eq!(split(&noise(5 * RATE)), vec![(0, 5 * RATE)]);
        assert_eq!(split(&noise(MAX)), vec![(0, MAX)]);
        assert_eq!(split(&[]), vec![(0, 0)]);
    }

    #[test]
    fn cuts_in_the_quiet_part() {
        let mut pcm = noise(60 * RATE);
        // Pausa de 1 s aos 22 s: dentro dos últimos 10 s do primeiro trecho.
        for s in &mut pcm[22 * RATE..23 * RATE] {
            *s = 0.0;
        }
        let parts = split(&pcm);
        let cut = parts[0].1;
        assert!(cut > 22 * RATE && cut < 23 * RATE, "{cut}");
    }

    #[test]
    fn chunks_cover_everything_within_the_limit() {
        let pcm = noise(95 * RATE + 123);
        let parts = split(&pcm);
        assert_eq!(parts[0].0, 0);
        assert_eq!(parts.last().unwrap().1, pcm.len());
        for pair in parts.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
        for (from, to) in &parts {
            assert!(to > from && to - from <= MAX);
            // Sem trecho quieto, o corte ainda fica nos últimos 10 s.
        }
        assert!(parts.len() >= 4);
    }
}
