//! Contêiner Ogg com Opus (RFC 3533 e RFC 7845): só o que a transcrição
//! precisa, que são os pacotes do primeiro fluxo, o cabeçalho `OpusHead` e a
//! posição final. A soma de verificação das páginas não é conferida: página
//! danificada vira pacote que o decodificador recusa.

use crate::Error;

/// Um pacote Opus não passa de 61 KB (48 quadros de 1275 bytes).
const PACKET_MAX: usize = 128 * 1024;
/// Posição "sem pacote terminado nesta página".
const NO_GRANULE: u64 = u64::MAX;

/// O fluxo Opus de um arquivo Ogg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    /// 1 ou 2.
    pub channels: u8,
    /// Amostras a descartar no começo, a 48 kHz.
    pub pre_skip: u16,
    /// Posição do fim do áudio, a 48 kHz, contando o `pre_skip`; 0 quando o
    /// arquivo não diz.
    pub granule: u64,
    /// Pacotes de áudio, em ordem.
    pub packets: Vec<Vec<u8>>,
}

impl Stream {
    /// Duração que o arquivo declara, em segundos (0 quando não declara).
    pub fn seconds(&self) -> u64 {
        self.granule.saturating_sub(u64::from(self.pre_skip)) / 48_000
    }
}

/// O arquivo começa como um Ogg.
pub fn is_ogg(bytes: &[u8]) -> bool {
    bytes.starts_with(b"OggS")
}

/// Lê o primeiro fluxo do arquivo. [`Error::Unsupported`] quando não é Ogg ou o
/// fluxo não é Opus de um ou dois canais; [`Error::Corrupt`] quando o Ogg
/// está quebrado antes do primeiro pacote de áudio. Um arquivo cortado no
/// fim devolve o que deu para ler.
pub fn read(bytes: &[u8]) -> Result<Stream, Error> {
    if !is_ogg(bytes) {
        return Err(Error::Unsupported);
    }
    let mut pos = 0usize;
    let mut serial: Option<[u8; 4]> = None;
    let mut partial: Vec<u8> = Vec::new();
    // Um pacote que começou numa página perdida não tem como ser montado.
    let mut skipping = false;
    let mut head: Option<(u8, u16)> = None;
    let mut seen = 0usize;
    let mut granule = 0u64;
    let mut packets: Vec<Vec<u8>> = Vec::new();

    while let Some(page) = bytes.get(pos..).filter(|rest| rest.len() >= 27) {
        if &page[..4] != b"OggS" || page[4] != 0 {
            break;
        }
        let continued = page[5] & 1 != 0;
        let position = u64::from_le_bytes(page[6..14].try_into().unwrap_or_default());
        let page_serial: [u8; 4] = page[14..18].try_into().unwrap_or_default();
        let segments = usize::from(page[26]);
        let Some(table) = page.get(27..27 + segments) else {
            break;
        };
        let body_len: usize = table.iter().map(|n| usize::from(*n)).sum();
        let Some(body) = page.get(27 + segments..27 + segments + body_len) else {
            break;
        };
        pos += 27 + segments + body_len;
        if *serial.get_or_insert(page_serial) != page_serial {
            continue;
        }
        if !continued {
            // A página anterior prometia continuar e esta começa outro pacote.
            partial.clear();
            skipping = false;
        } else if partial.is_empty() && seen > 0 {
            skipping = true;
        }
        let mut at = 0usize;
        for len in table.iter().map(|n| usize::from(*n)) {
            if !skipping {
                if partial.len() + len > PACKET_MAX {
                    return Err(Error::Corrupt);
                }
                partial.extend_from_slice(&body[at..at + len]);
            }
            at += len;
            if len == 255 {
                continue;
            }
            if std::mem::take(&mut skipping) {
                continue;
            }
            let packet = std::mem::take(&mut partial);
            match seen {
                0 => head = Some(opus_head(&packet)?),
                1 => {
                    if !packet.starts_with(b"OpusTags") {
                        return Err(Error::Corrupt);
                    }
                }
                _ => {
                    if !packet.is_empty() {
                        packets.push(packet);
                    }
                }
            }
            seen += 1;
        }
        if position != NO_GRANULE && seen > 2 {
            granule = granule.max(position);
        }
    }
    let (channels, pre_skip) = head.ok_or(Error::Corrupt)?;
    if packets.is_empty() {
        return Err(Error::Corrupt);
    }
    Ok(Stream {
        channels,
        pre_skip,
        granule,
        packets,
    })
}

/// Canais e `pre_skip` do cabeçalho de identificação (RFC 7845, 5.1).
fn opus_head(packet: &[u8]) -> Result<(u8, u16), Error> {
    if packet.len() < 19 || !packet.starts_with(b"OpusHead") {
        return Err(Error::Unsupported);
    }
    let (version, channels, family) = (packet[8], packet[9], packet[18]);
    // Versão maior que 15 muda o formato; família 0 é mono ou estéreo.
    if version > 15 || family != 0 || !(1..=2).contains(&channels) {
        return Err(Error::Unsupported);
    }
    Ok((channels, u16::from_le_bytes([packet[10], packet[11]])))
}

/// Monta páginas Ogg para os testes (sem soma de verificação).
#[cfg(test)]
pub(crate) mod build {
    /// Uma página com os segmentos dados (cada um com até 255 bytes).
    pub fn page(serial: u32, continued: bool, granule: u64, segments: &[&[u8]]) -> Vec<u8> {
        let mut out = b"OggS".to_vec();
        out.push(0);
        out.push(u8::from(continued));
        out.extend_from_slice(&granule.to_le_bytes());
        out.extend_from_slice(&serial.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.push(segments.len() as u8);
        for s in segments {
            out.push(s.len() as u8);
        }
        for s in segments {
            out.extend_from_slice(s);
        }
        out
    }

    pub fn head(channels: u8, pre_skip: u16, family: u8) -> Vec<u8> {
        let mut out = b"OpusHead".to_vec();
        out.push(1);
        out.push(channels);
        out.extend_from_slice(&pre_skip.to_le_bytes());
        out.extend_from_slice(&16_000u32.to_le_bytes());
        out.extend_from_slice(&0i16.to_le_bytes());
        out.push(family);
        out
    }

    pub fn tags() -> Vec<u8> {
        let mut out = b"OpusTags".to_vec();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    /// Cabeçalhos de um fluxo mono comum.
    pub fn start(serial: u32) -> Vec<u8> {
        let mut out = page(serial, false, 0, &[&head(1, 312, 0)]);
        out.extend(page(serial, false, 0, &[&tags()]));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::build::*;
    use super::*;

    #[test]
    fn reads_packets_in_order() {
        let mut file = start(7);
        file.extend(page(7, false, 312 + 960, &[b"um", b"dois"]));
        file.extend(page(7, false, 312 + 2880, &[b"tres"]));
        let s = read(&file).unwrap();
        assert_eq!((s.channels, s.pre_skip, s.granule), (1, 312, 312 + 2880));
        assert_eq!(
            s.packets,
            vec![b"um".to_vec(), b"dois".to_vec(), b"tres".to_vec()]
        );
    }

    #[test]
    fn joins_a_packet_across_segments_and_pages() {
        let big = vec![9u8; 255];
        let mut file = start(1);
        // 255 + 255 na primeira página, o resto (3 bytes) na seguinte.
        file.extend(page(1, false, NO_GRANULE, &[&big, &big]));
        file.extend(page(1, true, 5000, &[b"fim", b"outro"]));
        let s = read(&file).unwrap();
        assert_eq!(s.packets.len(), 2);
        assert_eq!(s.packets[0].len(), 513);
        assert!(s.packets[0].ends_with(b"fim"));
        assert_eq!(s.packets[1], b"outro");
        assert_eq!(s.granule, 5000);
    }

    #[test]
    fn a_packet_of_exactly_255_bytes_ends_with_an_empty_segment() {
        let big = vec![3u8; 255];
        let mut file = start(1);
        file.extend(page(1, false, 960, &[&big, b"", b"x"]));
        let s = read(&file).unwrap();
        assert_eq!(s.packets, vec![big, b"x".to_vec()]);
    }

    #[test]
    fn ignores_other_streams() {
        let mut file = start(1);
        file.extend(page(2, false, 0, &[b"video"]));
        file.extend(page(1, false, 960, &[b"voz"]));
        let s = read(&file).unwrap();
        assert_eq!(s.packets, vec![b"voz".to_vec()]);
    }

    #[test]
    fn a_truncated_tail_keeps_what_was_read() {
        let mut file = start(1);
        file.extend(page(1, false, 960, &[b"voz"]));
        let mut cut = page(1, false, 1920, &[b"perdido"]);
        cut.truncate(cut.len() - 3);
        file.extend(cut);
        let s = read(&file).unwrap();
        assert_eq!(s.packets, vec![b"voz".to_vec()]);
        assert_eq!(s.granule, 960);
    }

    #[test]
    fn a_continuation_without_its_start_is_dropped() {
        let mut file = start(1);
        file.extend(page(1, false, 960, &[b"voz"]));
        // Página "continuada" sem o começo do pacote: o resto dele é pulado.
        file.extend(page(1, true, 1920, &[b"resto", b"inteiro"]));
        let s = read(&file).unwrap();
        assert_eq!(s.packets, vec![b"voz".to_vec(), b"inteiro".to_vec()]);
    }

    #[test]
    fn refuses_what_is_not_opus() {
        assert_eq!(read(b"ID3\x04 mp3"), Err(Error::Unsupported));
        assert_eq!(read(b""), Err(Error::Unsupported));
        // Vorbis num Ogg.
        let vorbis = page(1, false, 0, &[b"\x01vorbis and some more bytes"]);
        assert_eq!(read(&vorbis), Err(Error::Unsupported));
        // Opus com mais de dois canais (família 1).
        let mut surround = page(1, false, 0, &[&head(6, 312, 1)]);
        surround.extend(page(1, false, 0, &[&tags()]));
        surround.extend(page(1, false, 960, &[b"voz"]));
        assert_eq!(read(&surround), Err(Error::Unsupported));
    }

    #[test]
    fn refuses_a_file_without_audio() {
        assert_eq!(read(&start(1)), Err(Error::Corrupt));
        assert_eq!(read(b"OggS"), Err(Error::Corrupt));
        let mut no_tags = page(1, false, 0, &[&head(1, 312, 0)]);
        no_tags.extend(page(1, false, 960, &[b"voz"]));
        assert_eq!(read(&no_tags), Err(Error::Corrupt));
    }

    #[test]
    fn refuses_an_endless_packet() {
        let big = vec![0u8; 255];
        let segments: Vec<&[u8]> = (0..255).map(|_| big.as_slice()).collect();
        let mut file = start(1);
        file.extend(page(1, false, NO_GRANULE, &segments));
        file.extend(page(1, true, NO_GRANULE, &segments));
        file.extend(page(1, true, NO_GRANULE, &segments));
        assert_eq!(read(&file), Err(Error::Corrupt));
    }

    #[test]
    fn seconds_come_from_the_last_position() {
        let mut file = start(1);
        file.extend(page(1, false, 312 + 48_000 * 90, &[b"voz"]));
        assert_eq!(read(&file).unwrap().seconds(), 90);
    }
}
