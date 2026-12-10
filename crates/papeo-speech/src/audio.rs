//! Áudio → mono a 16 kHz, como o Whisper recebe: Opus em Ogg (spec 58) e,
//! pelo `symphonia`, MP3, AAC (M4A/MP4 ou solto) e WAV (spec 59).

use crate::ogg::{self, Stream};
use crate::resample::Resampler;
use crate::{Error, RATE};
use opus_decoder::OpusDecoder;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as MediaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Decodifica um arquivo de áudio inteiro, reconhecendo o formato pelo
/// conteúdo. [`Error::Unsupported`] para o que não é Opus em Ogg, MP3, AAC
/// ou WAV; passar de `max_samples` é [`Error::TooLong`].
pub fn decode_any(bytes: Vec<u8>, max_samples: usize) -> Result<Vec<f32>, Error> {
    if ogg::is_ogg(&bytes) {
        let stream = ogg::read(&bytes)?;
        // O que o arquivo declara já basta para recusar, sem decodificar.
        if stream.seconds() > (max_samples / RATE) as u64 {
            return Err(Error::TooLong);
        }
        return decode(&stream, max_samples);
    }
    if !crate::looks_like_audio(&bytes) {
        return Err(Error::Unsupported);
    }
    decode_media(bytes, max_samples)
}

/// Pacotes de áudio aceitos num arquivo (ver [`decode_media`]).
const MAX_PACKETS: usize = 1_000_000;
/// Canais aceitos: gravação de voz tem um ou dois.
const MAX_CHANNELS: usize = 8;

/// MP3, AAC e WAV: mistura para mono a cada pacote e converte para 16 kHz
/// em fluxo. Pacote recusado é pulado; se a maioria for recusada, o arquivo
/// é dado por danificado.
fn decode_media(bytes: Vec<u8>, max_samples: usize) -> Result<Vec<f32>, Error> {
    let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| Error::Unsupported)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Error::Unsupported)?;
    let id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(Error::Unsupported)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|_| Error::Unsupported)?;
    let mut pcm: Vec<f32> = Vec::new();
    let mut resampler: Option<(u32, Resampler)> = None;
    let (mut samples, mut mono) = (Vec::<f32>::new(), Vec::<f32>::new());
    let (mut packets, mut refused) = (0usize, 0usize);
    // Fim do arquivo ou contêiner danificado dali em diante: vale o que veio.
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        packets += 1;
        // Trinta minutos são menos de 100 mil pacotes: arquivo que declara
        // milhões (vazios) não fica girando até o prazo.
        if packets > MAX_PACKETS {
            return Err(Error::Corrupt);
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            Err(MediaError::DecodeError(_) | MediaError::IoError(_)) => {
                refused += 1;
                continue;
            }
            Err(_) => break,
        };
        let (rate, channels) = (audio.spec().rate(), audio.spec().channels().count());
        if channels == 0 || channels > MAX_CHANNELS {
            return Err(Error::Unsupported);
        }
        let convert = match &mut resampler {
            Some((first, convert)) if *first == rate => convert,
            // A taxa mudou no meio: o resto não é o mesmo áudio.
            Some(_) => break,
            None => {
                let new = Resampler::new(rate).ok_or(Error::Unsupported)?;
                &mut resampler.insert((rate, new)).1
            }
        };
        samples.resize(audio.samples_interleaved(), 0.0);
        audio.copy_to_slice_interleaved(&mut samples[..]);
        mono.clear();
        mono.extend(samples.chunks_exact(channels).map(|frame| {
            let sum = frame.iter().sum::<f32>() / channels as f32;
            // O decodificador é quem diz o valor: nada fora de -1 a 1.
            if sum.is_finite() {
                sum.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }));
        convert.push(&mono, &mut pcm);
        if pcm.len() > max_samples {
            return Err(Error::TooLong);
        }
    }
    if let Some((_, convert)) = &mut resampler {
        convert.finish(&mut pcm);
    }
    if pcm.len() > max_samples {
        return Err(Error::TooLong);
    }
    if packets == 0 || refused * 2 > packets || pcm.is_empty() {
        return Err(Error::Corrupt);
    }
    Ok(pcm)
}

/// Decodifica o fluxo inteiro. Pacote que o decodificador recusa é pulado;
/// se a maioria for recusada, o arquivo é dado por danificado. Passar de
/// `max_samples` é [`Error::TooLong`].
pub fn decode(stream: &Stream, max_samples: usize) -> Result<Vec<f32>, Error> {
    let channels = usize::from(stream.channels);
    let mut decoder = OpusDecoder::new(RATE as u32, channels).map_err(|_| Error::Unsupported)?;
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

    /// Os mesmos tons a 44,1 kHz, estéreo com a direita na metade do
    /// volume, codificados pelo LAME (MP3) e pelo AAC do FFmpeg (em M4A e
    /// solto, ADTS). Gerados por `work/audio-e7/gerar.py` (fora do Git).
    const MP3: &[u8] = include_bytes!("../tests/data/tom.mp3");
    const M4A: &[u8] = include_bytes!("../tests/data/tom.m4a");
    const AAC: &[u8] = include_bytes!("../tests/data/tom.aac");

    /// Os tons em WAV de 16 bits, `rate` Hz, com `channels` canais iguais.
    fn wav(rate: u32, channels: u16) -> Vec<u8> {
        let mut data = Vec::new();
        for (hz, seconds) in [(440.0f32, 0.5f32), (0.0, 0.2), (880.0, 0.5)] {
            for i in 0..(rate as f32 * seconds) as usize {
                let x = (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5;
                for _ in 0..channels {
                    data.extend_from_slice(&((x * 32767.0) as i16).to_le_bytes());
                }
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    /// Os dois tons e o silêncio no lugar, em 16 kHz. O codificador
    /// acrescenta um pouco de silêncio no começo e no fim.
    fn has_the_tones(pcm: &[f32], what: &str) {
        let seconds = pcm.len() as f32 / RATE as f32;
        assert!((1.15..1.4).contains(&seconds), "{what}: {seconds} s");
        let (low, gap, high) = (&pcm[2400..7200], &pcm[9600..10_400], &pcm[13_600..18_400]);
        assert!((pitch(low) - 440.0).abs() < 30.0, "{what}: {}", pitch(low));
        assert!(
            (pitch(high) - 880.0).abs() < 60.0,
            "{what}: {}",
            pitch(high)
        );
        assert!(energy(low) > 0.01 && energy(high) > 0.01, "{what}");
        assert!(energy(gap) < energy(low) / 100.0, "{what}");
    }

    #[test]
    fn decodes_mp3_aac_and_wav_by_content() {
        for (bytes, what) in [(MP3, "mp3"), (M4A, "m4a"), (AAC, "aac")] {
            let pcm = decode_any(bytes.to_vec(), 10 * RATE).unwrap();
            has_the_tones(&pcm, what);
            // Estéreo 0,5 e 0,25 vira mono de 0,375: energia de 0,07.
            assert!((energy(&pcm[2400..7200]) - 0.07).abs() < 0.02, "{what}");
        }
        for (rate, channels) in [(44_100, 2), (8_000, 1), (48_000, 1)] {
            let pcm = decode_any(wav(rate, channels), 10 * RATE).unwrap();
            has_the_tones(&pcm, &format!("wav {rate}"));
        }
        // Em 16 kHz mono nada é convertido: o tamanho é o do arquivo.
        assert_eq!(decode_any(wav(16_000, 1), 10 * RATE).unwrap().len(), 19_200);
        // O Opus continua pelo caminho dele.
        assert_eq!(decode_any(TONE.to_vec(), 10 * RATE).unwrap().len(), 19_200);
    }

    #[test]
    fn refuses_what_is_not_an_accepted_format() {
        let pdf = b"%PDF-1.7 not audio at all, just a document".repeat(20);
        assert_eq!(decode_any(pdf, 10 * RATE), Err(Error::Unsupported));
        assert_eq!(decode_any(Vec::new(), 10 * RATE), Err(Error::Unsupported));
        // Começo de MP3 e nada que se decodifique depois.
        let mut fake = b"ID3\x04\x00\x00\x00\x00\x00\x00".to_vec();
        fake.extend_from_slice(&[0x55; 4000]);
        assert!(matches!(
            decode_any(fake, 10 * RATE),
            Err(Error::Unsupported | Error::Corrupt)
        ));
        // WAV com cabeçalho e sem áudio.
        let mut empty = wav(16_000, 1);
        empty.truncate(44);
        assert!(decode_any(empty, 10 * RATE).is_err());
    }

    #[test]
    fn other_formats_obey_the_limit_and_survive_a_cut() {
        for bytes in [MP3, M4A, AAC] {
            assert_eq!(decode_any(bytes.to_vec(), RATE / 2), Err(Error::TooLong));
        }
        assert_eq!(decode_any(wav(44_100, 2), RATE / 2), Err(Error::TooLong));
        // MP3 cortado no meio (download interrompido): vale o que veio.
        let half = decode_any(MP3[..MP3.len() / 2].to_vec(), 10 * RATE).unwrap();
        assert!((0.4..0.8).contains(&(half.len() as f32 / RATE as f32)));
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
