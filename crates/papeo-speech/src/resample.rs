//! Conversão de taxa para 16 kHz, em fluxo (spec 59).
//!
//! O áudio que não é Opus chega em qualquer taxa (aceitas: 4 a 192 kHz). A
//! conversão
//! é feita pacote a pacote, para a memória não crescer com a taxa do
//! arquivo: filtro de seno cardinal com janela de Hann, cortando na menor
//! das duas taxas, lido de uma tabela pronta.

use crate::RATE;

/// Cruzamentos por zero do filtro de cada lado: o bastante para a fala.
const ZEROS: f64 = 8.0;
/// Pontos da tabela por amostra de entrada.
const STEPS: usize = 64;

/// Taxas aceitas na entrada.
pub const RATES: std::ops::RangeInclusive<u32> = 4_000..=192_000;

pub struct Resampler {
    /// Amostras de entrada por amostra de saída.
    step: f64,
    /// Alcance do filtro para cada lado, em amostras de entrada.
    half: usize,
    /// O filtro de 0 a `half`, com [`STEPS`] pontos por amostra.
    table: Vec<f32>,
    /// Entrada que ainda conta para alguma saída; `buf[0]` é a de número
    /// `start`.
    buf: Vec<f32>,
    start: u64,
    /// Amostras de entrada recebidas e de saída feitas.
    seen: u64,
    made: u64,
    /// A entrada já está em 16 kHz: passa direto.
    same: bool,
}

impl Resampler {
    /// `None` com taxa fora de [`RATES`].
    pub fn new(rate: u32) -> Option<Resampler> {
        if !RATES.contains(&rate) {
            return None;
        }
        let step = f64::from(rate) / RATE as f64;
        // Corta na menor das duas taxas.
        let scale = (1.0 / step).min(1.0);
        let half = (ZEROS / scale).ceil() as usize;
        let table = (0..=half * STEPS + 1)
            .map(|i| {
                let x = i as f64 / STEPS as f64;
                if x >= half as f64 {
                    return 0.0;
                }
                let at = std::f64::consts::PI * scale * x;
                let sinc = if at == 0.0 { 1.0 } else { at.sin() / at };
                let hann = 0.5 + 0.5 * (std::f64::consts::PI * x / half as f64).cos();
                (scale * sinc * hann) as f32
            })
            .collect();
        Some(Resampler {
            step,
            half,
            table,
            buf: Vec::new(),
            start: 0,
            seen: 0,
            made: 0,
            same: rate as usize == RATE,
        })
    }

    /// Recebe mais entrada e acrescenta a `out` o que já dá para calcular.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.same {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        self.seen += input.len() as u64;
        self.run(out, None);
    }

    /// Fim da entrada: calcula o resto, com silêncio depois do fim.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.same {
            return;
        }
        let total = (self.seen as f64 / self.step).ceil() as u64;
        self.buf.resize(self.buf.len() + self.half + 1, 0.0);
        self.seen += self.half as u64 + 1;
        self.run(out, Some(total));
    }

    fn run(&mut self, out: &mut Vec<f32>, total: Option<u64>) {
        let half = self.half as f64;
        loop {
            if total.is_some_and(|total| self.made >= total) {
                break;
            }
            let center = self.made as f64 * self.step;
            // Falta entrada para esta saída.
            if center + half >= self.seen as f64 {
                break;
            }
            let first = (center - half).ceil().max(self.start as f64) as u64;
            let last = (center + half).floor() as u64;
            let mut sum = 0.0f32;
            for i in first..=last {
                let x = (i as f64 - center).abs() * STEPS as f64;
                let at = x as usize;
                let part = (x - at as f64) as f32;
                let weight = self.table[at] + (self.table[at + 1] - self.table[at]) * part;
                sum += self.buf[(i - self.start) as usize] * weight;
            }
            out.push(sum);
            self.made += 1;
        }
        // O que nenhuma saída futura alcança sai da memória.
        let keep = (self.made as f64 * self.step - half).floor().max(0.0) as u64;
        if keep > self.start {
            let gone = ((keep - self.start) as usize).min(self.buf.len());
            self.buf.drain(..gone);
            self.start += gone as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f32, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    fn convert(rate: u32, input: &[f32], piece: usize) -> Vec<f32> {
        let mut r = Resampler::new(rate).unwrap();
        let mut out = Vec::new();
        for part in input.chunks(piece) {
            r.push(part, &mut out);
        }
        r.finish(&mut out);
        out
    }

    fn pitch(pcm: &[f32]) -> f32 {
        let crossings = pcm
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        crossings as f32 / 2.0 / (pcm.len() as f32 / RATE as f32)
    }

    fn level(pcm: &[f32]) -> f32 {
        (pcm.iter().map(|x| x * x).sum::<f32>() / pcm.len() as f32).sqrt()
    }

    #[test]
    fn keeps_pitch_length_and_level() {
        for rate in [8_000, 11_025, 22_050, 44_100, 48_000, 96_000] {
            let out = convert(rate, &tone(rate, 440.0, 1.0), 1024);
            assert!(
                (out.len() as i64 - RATE as i64).abs() <= 1,
                "{rate}: {}",
                out.len()
            );
            let middle = &out[2000..14_000];
            assert!(
                (pitch(middle) - 440.0).abs() < 5.0,
                "{rate}: {}",
                pitch(middle)
            );
            // Seno de amplitude 0,5: valor eficaz de 0,354.
            assert!(
                (level(middle) - 0.354).abs() < 0.01,
                "{rate}: {}",
                level(middle)
            );
        }
    }

    #[test]
    fn removes_what_16_khz_cannot_carry() {
        // 12 kHz não cabe em 16 kHz: sem o filtro viraria um tom de 4 kHz.
        let out = convert(48_000, &tone(48_000, 12_000.0, 1.0), 4096);
        assert!(
            level(&out[2000..14_000]) < 0.01,
            "{}",
            level(&out[2000..14_000])
        );
    }

    #[test]
    fn the_piece_size_does_not_change_the_result() {
        let input = tone(44_100, 700.0, 0.5);
        let whole = convert(44_100, &input, input.len());
        assert_eq!(whole, convert(44_100, &input, 1));
        assert_eq!(whole, convert(44_100, &input, 577));
    }

    #[test]
    fn sixteen_khz_passes_through_and_odd_rates_are_refused() {
        let input = tone(16_000, 300.0, 0.1);
        assert_eq!(convert(16_000, &input, 100), input);
        assert!(Resampler::new(3_999).is_none());
        assert!(Resampler::new(192_001).is_none());
    }

    #[test]
    fn memory_does_not_grow_with_the_input() {
        let mut r = Resampler::new(48_000).unwrap();
        let mut out = Vec::new();
        let piece = tone(48_000, 440.0, 0.1);
        for _ in 0..50 {
            r.push(&piece, &mut out);
            assert!(
                r.buf.len() < piece.len() + 2 * r.half + 8,
                "{}",
                r.buf.len()
            );
        }
    }
}
