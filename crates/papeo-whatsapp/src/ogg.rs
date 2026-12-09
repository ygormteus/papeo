//! Mensagem de voz gravada na janela (spec 52, R48): o WebView2 grava Opus
//! dentro de WebM; o WhatsApp quer o mesmo Opus dentro de Ogg. Só troca o
//! envelope (os pacotes de áudio são os mesmos), sem decodificar.

/// Áudio de voz pronto para enviar.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    pub ogg: Vec<u8>,
    /// Duração em segundos (arredondada para cima).
    pub seconds: u32,
}

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const CLUSTER: u32 = 0x1F43_B675;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const SIMPLE_BLOCK: u32 = 0xA3;

/// Teto do áudio (a gravação para antes disso).
const MAX_PACKETS: usize = 200_000;

/// Inteiro de tamanho variável do EBML. `keep_marker`: ids guardam o bit
/// de marca; tamanhos não. Devolve (valor, bytes lidos, tamanho
/// desconhecido).
fn vint(data: &[u8], keep_marker: bool) -> Option<(u64, usize, bool)> {
    let first = *data.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || data.len() < len {
        return None;
    }
    // Bits do valor no primeiro byte (o de 8 bytes não tem nenhum).
    let low = (0xFFu16 >> len) as u8;
    let mask = if keep_marker { 0xFF } else { low };
    let mut value = u64::from(first & mask);
    let mut all_ones = (first & low) == low;
    for b in &data[1..len] {
        value = (value << 8) | u64::from(*b);
        all_ones &= *b == 0xFF;
    }
    Some((value, len, !keep_marker && all_ones))
}

/// Pacotes Opus e o cabeçalho (`OpusHead`) de uma gravação WebM.
/// O cabeçalho Opus (se veio) e os pacotes, em ordem.
type Demuxed = (Option<Vec<u8>>, Vec<Vec<u8>>);

fn demux(webm: &[u8]) -> Result<Demuxed, String> {
    let bad = || "gravação ilegível".to_owned();
    let mut head = None;
    let mut codec_ok = false;
    let mut packets = Vec::new();
    let mut at = 0usize;
    let mut first = true;
    while at < webm.len() {
        let (id, id_len, _) = vint(&webm[at..], true).ok_or_else(bad)?;
        let (size, size_len, unknown) = vint(&webm[at + id_len..], false).ok_or_else(bad)?;
        if first && id != u64::from(EBML) {
            return Err(bad());
        }
        first = false;
        let body = at + id_len + size_len;
        let id = u32::try_from(id).map_err(|_| bad())?;
        // Elementos que contêm outros: entra neles.
        if matches!(id, SEGMENT | TRACKS | TRACK_ENTRY | CLUSTER | BLOCK_GROUP) {
            at = body;
            continue;
        }
        if unknown {
            return Err(bad());
        }
        let end = body
            .checked_add(usize::try_from(size).map_err(|_| bad())?)
            .filter(|e| *e <= webm.len())
            .ok_or_else(bad)?;
        let content = &webm[body..end];
        match id {
            CODEC_ID => codec_ok = content == b"A_OPUS",
            CODEC_PRIVATE => head = Some(content.to_vec()),
            SIMPLE_BLOCK | BLOCK => {
                let (_, track_len, _) = vint(content, false).ok_or_else(bad)?;
                // Número da faixa, 2 bytes de tempo e 1 de sinais.
                let start = track_len + 3;
                let flags = *content.get(track_len + 2).ok_or_else(bad)?;
                if flags & 0x06 != 0 {
                    return Err("gravação com quadros agrupados".to_owned());
                }
                if content.len() > start {
                    packets.push(content[start..].to_vec());
                    if packets.len() > MAX_PACKETS {
                        return Err("gravação longa demais".to_owned());
                    }
                }
            }
            _ => {}
        }
        at = end;
    }
    if !codec_ok {
        return Err("a gravação não é Opus".to_owned());
    }
    Ok((
        head.filter(|h| h.starts_with(b"OpusHead") && h.len() >= 19),
        packets,
    ))
}

/// Amostras (a 48 kHz) de um pacote Opus, pelo byte de configuração.
fn samples(packet: &[u8]) -> u64 {
    let Some(&toc) = packet.first() else {
        return 0;
    };
    let config = toc >> 3;
    let frame: u64 = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => [480, 960][usize::from(config % 2)],
        _ => [120, 240, 480, 960][usize::from(config % 4)],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u64::from(packet.get(1).map_or(0, |b| b & 0x3F)),
    };
    frame * frames
}

/// CRC das páginas Ogg (polinômio 0x04C11DB7, sem reflexão nem inversão).
fn crc(data: &[u8]) -> u32 {
    let mut c: u32 = 0;
    for b in data {
        c ^= u32::from(*b) << 24;
        for _ in 0..8 {
            c = if c & 0x8000_0000 != 0 {
                (c << 1) ^ 0x04C1_1DB7
            } else {
                c << 1
            };
        }
    }
    c
}

struct Writer {
    out: Vec<u8>,
    seq: u32,
}

const SERIAL: u32 = 0x5061_7065;

impl Writer {
    fn page(&mut self, packets: &[&[u8]], granule: u64, flags: u8) {
        let mut lacing = Vec::new();
        for p in packets {
            let mut n = p.len();
            while n >= 255 {
                lacing.push(255u8);
                n -= 255;
            }
            lacing.push(n as u8);
        }
        let start = self.out.len();
        self.out.extend_from_slice(b"OggS");
        self.out.push(0);
        self.out.push(flags);
        self.out.extend_from_slice(&granule.to_le_bytes());
        self.out.extend_from_slice(&SERIAL.to_le_bytes());
        self.out.extend_from_slice(&self.seq.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        self.out.push(lacing.len() as u8);
        self.out.extend_from_slice(&lacing);
        for p in packets {
            self.out.extend_from_slice(p);
        }
        let sum = crc(&self.out[start..]);
        self.out[start + 22..start + 26].copy_from_slice(&sum.to_le_bytes());
        self.seq += 1;
    }
}

/// Segmentos de lacing que um pacote ocupa.
fn segments(p: &[u8]) -> usize {
    p.len() / 255 + 1
}

/// Troca o envelope WebM de uma gravação Opus por Ogg.
pub fn webm_to_ogg(webm: &[u8]) -> Result<Voice, String> {
    let (head, packets) = demux(webm)?;
    if packets.is_empty() {
        return Err("gravação vazia".to_owned());
    }
    // Sem o cabeçalho na gravação: mono, 48 kHz, o atraso padrão.
    let head = head.unwrap_or_else(|| {
        let mut h = b"OpusHead".to_vec();
        h.extend_from_slice(&[1, 1]);
        h.extend_from_slice(&312u16.to_le_bytes());
        h.extend_from_slice(&48_000u32.to_le_bytes());
        h.extend_from_slice(&[0, 0, 0]);
        h
    });
    let pre_skip = u64::from(u16::from_le_bytes([head[10], head[11]]));
    let mut w = Writer {
        out: Vec::with_capacity(webm.len() + 4096),
        seq: 0,
    };
    w.page(&[&head], 0, 0x02);
    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&5u32.to_le_bytes());
    tags.extend_from_slice(b"Papeo");
    tags.extend_from_slice(&0u32.to_le_bytes());
    w.page(&[&tags], 0, 0);
    let mut granule = 0u64;
    let mut page: Vec<&[u8]> = Vec::new();
    let mut used = 0usize;
    for (i, p) in packets.iter().enumerate() {
        let need = segments(p);
        if need > 255 {
            return Err("pacote de áudio grande demais".to_owned());
        }
        if used + need > 255 {
            w.page(&page, granule, 0);
            page.clear();
            used = 0;
        }
        page.push(p);
        used += need;
        granule += samples(p);
        if i + 1 == packets.len() {
            w.page(&page, granule, 0x04);
        }
    }
    let seconds = granule.saturating_sub(pre_skip).div_ceil(48_000);
    Ok(Voice {
        ogg: w.out,
        seconds: u32::try_from(seconds).unwrap_or(u32::MAX).max(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        // Tamanho em 8 bytes (marca 0x01).
        v.push(0x01);
        v.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        v.extend_from_slice(body);
        v
    }

    fn webm(packets: &[Vec<u8>]) -> Vec<u8> {
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1]);
        head.extend_from_slice(&312u16.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]);
        let mut track = el(&[0x86], b"A_OPUS");
        track.extend(el(&[0x63, 0xA2], &head));
        let tracks = el(&[0x16, 0x54, 0xAE, 0x6B], &el(&[0xAE], &track));
        let mut cluster = el(&[0xE7], &[0]);
        for p in packets {
            let mut block = vec![0x81, 0, 0, 0x80];
            block.extend_from_slice(p);
            cluster.extend(el(&[0xA3], &block));
        }
        let mut seg = tracks;
        // Cluster de tamanho desconhecido, como o do MediaRecorder.
        seg.extend_from_slice(&[
            0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ]);
        seg.extend(cluster);
        let mut out = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"webm"));
        out.extend_from_slice(&[
            0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ]);
        out.extend(seg);
        out
    }

    /// Páginas da saída: (sinais, granule, pacotes).
    fn pages(ogg: &[u8]) -> Vec<(u8, u64, usize)> {
        let mut at = 0;
        let mut out = Vec::new();
        while at < ogg.len() {
            assert_eq!(&ogg[at..at + 4], b"OggS");
            let n = usize::from(ogg[at + 26]);
            let lacing = &ogg[at + 27..at + 27 + n];
            let body: usize = lacing.iter().map(|b| usize::from(*b)).sum();
            let len = 27 + n + body;
            let mut page = ogg[at..at + len].to_vec();
            let stored = u32::from_le_bytes(page[22..26].try_into().unwrap());
            page[22..26].copy_from_slice(&[0; 4]);
            assert_eq!(crc(&page), stored, "CRC da página");
            let packets = lacing.iter().filter(|b| **b < 255).count();
            let granule = u64::from_le_bytes(ogg[at + 6..at + 14].try_into().unwrap());
            out.push((ogg[at + 5], granule, packets));
            at += len;
        }
        out
    }

    #[test]
    fn crc_matches_the_ogg_check_value() {
        assert_eq!(crc(b"123456789"), 0x89A1_897F);
    }

    #[test]
    fn remuxes_webm_opus_into_ogg() {
        // Pacotes de 20 ms (config 1 de SILK, um quadro) e um de 300 bytes.
        let mut packets: Vec<Vec<u8>> = (0..150).map(|i| vec![0x08, i as u8, 1, 2]).collect();
        packets.push({
            let mut p = vec![0x08];
            p.extend(std::iter::repeat_n(7, 299));
            p
        });
        let v = webm_to_ogg(&webm(&packets)).unwrap();
        let p = pages(&v.ogg);
        assert_eq!(p[0], (0x02, 0, 1), "OpusHead no começo");
        assert_eq!(p[1], (0, 0, 1), "OpusTags");
        let audio: usize = p[2..].iter().map(|x| x.2).sum();
        assert_eq!(audio, 151, "todos os pacotes");
        let last = p.last().unwrap();
        assert_eq!(last.0, 0x04, "fim do fluxo");
        assert_eq!(last.1, 151 * 960, "granule = amostras");
        assert_eq!(v.seconds, 4, "151 × 20 ms menos o atraso, para cima");
        assert!(v.ogg.windows(8).any(|w| w == b"OpusHead"));
    }

    #[test]
    fn opus_durations() {
        assert_eq!(samples(&[0x08]), 960);
        assert_eq!(samples(&[0x78]), 960, "híbrido 20 ms");
        assert_eq!(samples(&[0xF8]), 960, "CELT 20 ms");
        assert_eq!(samples(&[0x09]), 1920, "dois quadros");
        assert_eq!(samples(&[0x0B, 0x03]), 2880, "três quadros");
    }

    #[test]
    fn refuses_what_is_not_webm_opus() {
        assert!(webm_to_ogg(b"RIFF....WAVE").is_err());
        assert!(webm_to_ogg(&[]).is_err());
        let mut no_opus = webm(&[vec![0x08, 1]]);
        let at = no_opus.windows(6).position(|w| w == b"A_OPUS").unwrap();
        no_opus[at..at + 6].copy_from_slice(b"A_VORB");
        assert!(webm_to_ogg(&no_opus).is_err());
    }
}
