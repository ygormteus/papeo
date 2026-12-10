//! Opus → mono a 16 kHz, como o Whisper recebe.

use crate::ogg::Stream;
use crate::{Error, RATE};
use opus_decoder::OpusDecoder;

/// Decodifica o fluxo inteiro. Pacote que o decodificador recusa é pulado;
/// se a maioria for recusada, o arquivo é dado por danificado. Passar de
/// `max_samples` é [`Error::TooLong`].
pub fn decode(stream: &Stream, max_samples: usize) -> Result<Vec<f32>, Error> {
    let channels = usize::from(stream.channels);
    let mut decoder = OpusDecoder::new(RATE as u32, channels).map_err(|_| Error::NotOpus)?;
    let mut frame = vec![0i16; decoder.max_frame_size_per_channel() * channels];
    let mut pcm: Vec<f32> = Vec::new();
    let mut refused = 0usize;
    for packet in &stream.packets {
        let Ok(samples) = decoder.decode(packet, &mut frame, false) else {
            refused += 1;
            continue;
        };
        if pcm.len() + samples > max_samples.saturating_add(RATE) {
            return Err(Error::TooLong);
        }
        pcm.extend(
            frame[..samples * channels].chunks_exact(channels).map(|c| {
                c.iter().map(|s| f32::from(*s)).sum::<f32>() / (channels as f32 * 32768.0)
            }),
        );
    }
    if refused * 2 > stream.packets.len() {
        return Err(Error::Corrupt);
    }
    // Começo que o codificador pede para descartar e fim que o arquivo
    // declara (o último pacote costuma passar do fim do áudio).
    let skip = (usize::from(stream.pre_skip) * RATE / 48_000).min(pcm.len());
    pcm.drain(..skip);
    let declared = stream.granule.saturating_sub(u64::from(stream.pre_skip)) / 3;
    if declared > 0 {
        pcm.truncate(usize::try_from(declared).unwrap_or(usize::MAX));
    }
    if pcm.len() > max_samples {
        return Err(Error::TooLong);
    }
    if pcm.is_empty() {
        return Err(Error::Corrupt);
    }
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ogg;

    /// 0,5 s de 440 Hz, 0,2 s de silêncio e 0,5 s de 880 Hz, codificados
    /// como a voz do WhatsApp (SILK, 16 kHz, mono, 16 kbps) pelo libopus.
    const TONE: &[u8] = include_bytes!("../tests/data/tom.ogg");

    /// Passagens por zero por segundo, divididas por dois: a frequência.
    fn pitch(pcm: &[f32]) -> f32 {
        let crossings = pcm
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        crossings as f32 / 2.0 / (pcm.len() as f32 / RATE as f32)
    }

    fn energy(pcm: &[f32]) -> f32 {
        pcm.iter().map(|x| x * x).sum::<f32>() / pcm.len() as f32
    }

    #[test]
    fn decodes_voice_note_audio() {
        let stream = ogg::read(TONE).unwrap();
        assert_eq!((stream.channels, stream.pre_skip), (1, 312));
        let pcm = decode(&stream, 10 * RATE).unwrap();
        // 1,2 s declarados no arquivo.
        assert_eq!(pcm.len(), 19_200);
        // O meio de cada tom e o silêncio entre eles.
        let (low, gap, high) = (&pcm[1600..6400], &pcm[9000..10_500], &pcm[12_800..17_600]);
        assert!((pitch(low) - 440.0).abs() < 30.0, "{}", pitch(low));
        assert!((pitch(high) - 880.0).abs() < 60.0, "{}", pitch(high));
        assert!(energy(low) > 0.01 && energy(high) > 0.01);
        assert!(energy(gap) < energy(low) / 100.0);
    }

    #[test]
    fn refuses_audio_over_the_limit() {
        let stream = ogg::read(TONE).unwrap();
        assert_eq!(decode(&stream, RATE / 2), Err(Error::TooLong));
    }

    #[test]
    fn refuses_packets_that_are_not_opus() {
        let mut stream = ogg::read(TONE).unwrap();
        for p in &mut stream.packets {
            // Código de 3 (quadros arbitrários) com contagem zero: inválido.
            *p = vec![0x03, 0x00];
        }
        assert_eq!(decode(&stream, 10 * RATE), Err(Error::Corrupt));
    }

    #[test]
    fn skips_one_bad_packet() {
        let mut stream = ogg::read(TONE).unwrap();
        stream.packets[10] = vec![0x03, 0x00];
        stream.granule = 0;
        let pcm = decode(&stream, 10 * RATE).unwrap();
        assert!(pcm.len() > 18_000);
    }
}
