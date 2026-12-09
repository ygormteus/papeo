//! Chamadas pelo leitor (spec 53): o que toca, o que parou de tocar e a
//! chamada de voz em curso (uma por vez).
//!
//! O áudio entra e sai em blocos de 960 amostras (60 ms), 16 kHz, mono,
//! `i16`, pelos canais de [`CallAudio`]; quem os alimenta é o app.

use super::{jid_text, Session, Sink};
use crate::event::WaEvent;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use whatsapp_rust::prelude::*;
use whatsapp_rust::voip::CallHandle;
use whatsapp_rust::wacore::types::call::{CallAction, ElsewhereOutcome, IncomingCall};
use whatsapp_rust::wacore::types::events::Event;
use whatsapp_rust::wacore::voip_control::events::CallEvent;
use whatsapp_rust::wacore::voip_control::signaling::CallPhase;

/// Amostras por bloco de áudio (60 ms a 16 kHz).
pub const CALL_FRAME: usize = 960;
/// Uma chamada que toca há mais que isso já parou (R3).
pub const RING_SECS: u64 = 60;
/// Chamadas tocando guardadas ao mesmo tempo (as mais velhas saem).
const RING_MAX: usize = 8;
/// Ofertas que pararam de tocar (prazo, fila) ficam lembradas até o aviso
/// de perdida chegar: o tipo e a conversa certos na linha, sem aviso em dobro.
const PAST_SECS: u64 = 600;
const PAST_MAX: usize = 32;
/// Número do código provisório de cada chamada feita.
static START_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Chamada recebida (R1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallOffer {
    pub id: String,
    /// Conversa: o grupo, ou quem liga (pelo número quando a oferta traz).
    pub chat: String,
    /// Quem liga pelo LID, quando a oferta traz também o número (o par).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lid: Option<String>,
    pub video: bool,
    pub group: bool,
    /// Veio da fila de quando o leitor estava desconectado: não toca.
    pub offline: bool,
    /// Só o aviso da oferta (sem mídia): não dá para atender aqui.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub notice: bool,
    /// Segundos Unix.
    pub ts: i64,
}

impl CallOffer {
    /// Dá para atender pelo leitor: voz, individual (etapa 2).
    pub fn answerable(&self) -> bool {
        !self.video && !self.group && !self.notice
    }
}

/// Como terminou uma chamada (linha na conversa, R6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallOutcome {
    /// Recebida e não atendida.
    Missed,
    AnsweredElsewhere,
    RejectedElsewhere,
    /// Recusada aqui.
    Rejected,
    /// Conversada (recebida ou feita).
    Talked,
    /// Feita e não conversada (sem resposta, recusada do outro lado).
    Unanswered,
}

/// Problema da chamada em curso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallProblem {
    /// A rede até o servidor de mídia não abriu ou caiu.
    Network,
    /// O som chega e não vira som (codec que o leitor não toca).
    Codec,
    /// O som da outra pessoa parou de chegar.
    Stalled,
    /// A chamada não montou o caminho do som.
    Setup,
}

/// Situação da chamada em curso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum CallState {
    /// Feita, esperando o servidor.
    Calling,
    /// Feita, tocando do outro lado.
    Ringing,
    /// Atendida, montando o som.
    Connecting,
    /// Com som.
    Active,
    /// Aviso sem encerrar.
    Trouble { problem: CallProblem },
    Ended {
        /// Chegou a ter som.
        talked: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        problem: Option<CallProblem>,
    },
}

/// Microfone e alto-falante da chamada: blocos de [`CALL_FRAME`] amostras.
pub struct CallAudio {
    pub mic: async_channel::Receiver<Vec<i16>>,
    pub speaker: async_channel::Sender<Vec<i16>>,
}

struct Ring {
    call: Box<IncomingCall>,
    offer: CallOffer,
    at: Instant,
}

/// Chamadas tocando e a em curso, da sessão.
#[derive(Default)]
pub(crate) struct CallBook {
    ringing: Vec<Ring>,
    /// Paradas sem desfecho ainda (ver `PAST_SECS`).
    past: Vec<(Instant, CallOffer)>,
    /// Em curso (ou começando: sem `handle` ainda).
    live: Option<Live>,
}

struct Live {
    id: String,
    chat: String,
    handle: Option<CallHandle>,
    /// Desligada antes de a biblioteca entregar a chamada: encerra ao chegar.
    cancel: bool,
    /// Mudo pedido antes de a biblioteca entregar a chamada.
    muted: bool,
}

/// A vaga reservada enquanto a biblioteca monta a chamada: se o pedido cai
/// (erro, prazo do app, sessão parando), ela volta a ficar livre.
struct Claim<'a> {
    calls: &'a Calls,
    id: String,
    armed: bool,
    /// A oferta atendida: se o pedido cai, volta a ser lembrada (o aviso de
    /// perdida que vier ainda acha o tipo e a conversa, sem aviso em dobro).
    offer: Option<CallOffer>,
}

impl Claim<'_> {
    /// A chamada saiu: a vaga fica com ela (`follow` a solta no fim).
    fn keep(mut self) {
        self.armed = false;
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut b = book(self.calls);
            if b.live.as_ref().is_some_and(|l| l.id == self.id) {
                b.live = None;
            }
            if let Some(offer) = self.offer.take() {
                b.remember(offer);
            }
        }
    }
}

impl CallBook {
    fn prune(&mut self) {
        let limit = Duration::from_secs(RING_SECS);
        let (old, keep): (Vec<Ring>, Vec<Ring>) = std::mem::take(&mut self.ringing)
            .into_iter()
            .partition(|r| r.at.elapsed() >= limit);
        self.ringing = keep;
        for r in old {
            self.remember(r.offer);
        }
    }

    /// Guarda a oferta que parou de tocar; `false` se já estava guardada.
    fn remember(&mut self, offer: CallOffer) -> bool {
        let limit = Duration::from_secs(PAST_SECS);
        self.past.retain(|(at, _)| at.elapsed() < limit);
        if self.past.iter().any(|(_, o)| o.id == offer.id) {
            return false;
        }
        if self.past.len() >= PAST_MAX {
            self.past.remove(0);
        }
        self.past.push((Instant::now(), offer));
        true
    }

    /// A oferta, tocando ou lembrada, sai do caderno.
    fn forget(&mut self, id: &str) -> Option<CallOffer> {
        self.prune();
        if let Some(r) = self.take(id) {
            return Some(r.offer);
        }
        let at = self.past.iter().position(|(_, o)| o.id == id)?;
        Some(self.past.remove(at).1)
    }

    fn ring(&mut self, call: Box<IncomingCall>, offer: CallOffer) -> bool {
        self.prune();
        if self.ringing.iter().any(|r| r.offer.id == offer.id) {
            return false;
        }
        if self.ringing.len() >= RING_MAX {
            let old = self.ringing.remove(0);
            self.remember(old.offer);
        }
        self.ringing.push(Ring {
            call,
            offer,
            at: Instant::now(),
        });
        true
    }

    fn take(&mut self, id: &str) -> Option<Ring> {
        let at = self.ringing.iter().position(|r| r.offer.id == id)?;
        Some(self.ringing.remove(at))
    }
}

pub(crate) type Calls = Arc<Mutex<CallBook>>;

fn book(calls: &Calls) -> std::sync::MutexGuard<'_, CallBook> {
    calls.lock().unwrap_or_else(|p| p.into_inner())
}

/// A oferta como o Papeo a guarda.
fn offer_of(call: &IncomingCall) -> Option<CallOffer> {
    let ts = call
        .timestamp
        .map(|t| t.as_secs())
        .unwrap_or_else(whatsapp_rust::wacore::time::now_secs);
    match &call.action {
        CallAction::Offer {
            call_id,
            call_creator,
            caller_pn,
            is_video,
            group_jid,
            ..
        } => {
            let creator = jid_text(call_creator);
            let pn = caller_pn.as_ref().map(jid_text);
            let chat = match (group_jid, &pn) {
                (Some(g), _) => jid_text(g),
                (None, Some(pn)) => pn.clone(),
                (None, None) => creator.clone(),
            };
            let lid = (pn.is_some() && creator.ends_with("@lid")).then_some(creator);
            Some(CallOffer {
                id: call_id.clone(),
                chat,
                lid,
                video: *is_video,
                group: group_jid.is_some(),
                offline: call.offline,
                notice: false,
                ts,
            })
        }
        CallAction::OfferNotice {
            call_id,
            call_creator,
            is_video,
            is_group,
        } => Some(CallOffer {
            id: call_id.clone(),
            chat: jid_text(call_creator),
            lid: None,
            video: *is_video,
            group: *is_group,
            offline: call.offline,
            notice: true,
            ts,
        }),
        _ => None,
    }
}

/// Eventos de chamada da biblioteca; `false` se o evento não é de chamada
/// (ou é sinal interno da chamada em curso).
pub(crate) fn on_call(event: &Event, calls: &Calls, sink: &Sink) -> bool {
    match event {
        Event::IncomingCall(call) => {
            let Some(offer) = offer_of(call) else {
                return true;
            };
            // Só a oferta com mídia pode ser atendida aqui; o aviso de
            // grupo e a fila toca só como aviso.
            let fresh = if offer.offline {
                book(calls).remember(offer.clone())
            } else {
                book(calls).ring(call.clone(), offer.clone())
            };
            if fresh {
                sink(WaEvent::CallRing(offer));
            }
            true
        }
        Event::MissedCall(m) => {
            gone(
                calls,
                sink,
                &m.call_id,
                &m.from,
                m.timestamp.as_secs(),
                CallOutcome::Missed,
            );
            true
        }
        Event::CallEndedElsewhere(e) => {
            let outcome = match e.outcome {
                ElsewhereOutcome::Accepted => CallOutcome::AnsweredElsewhere,
                _ => CallOutcome::RejectedElsewhere,
            };
            gone(
                calls,
                sink,
                &e.call_id,
                &e.from,
                e.timestamp.as_secs(),
                outcome,
            );
            true
        }
        _ => false,
    }
}

fn gone(calls: &Calls, sink: &Sink, id: &str, from: &Jid, ts: i64, outcome: CallOutcome) {
    let known = book(calls).forget(id);
    let offer = match known {
        Some(o) => o,
        // Fora do caderno (fila sem a oferta, ou esquecida).
        None => CallOffer {
            id: id.to_owned(),
            chat: jid_text(from),
            lid: None,
            video: false,
            group: false,
            offline: true,
            notice: false,
            ts,
        },
    };
    sink(WaEvent::CallGone { offer, outcome });
}

/// O sinal da biblioteca vira problema da chamada (`true`: encerra).
fn problem_of(event: &CallEvent) -> Option<(CallProblem, bool)> {
    Some(match event {
        CallEvent::RelayAllocateFailed(_)
        | CallEvent::RelayAllocateTimedOut
        | CallEvent::RelayReconnectTimedOut => (CallProblem::Network, true),
        CallEvent::MediaSetupFailed(_) => (CallProblem::Setup, true),
        CallEvent::AudioSilent { .. }
        | CallEvent::AudioFormatMismatch { .. }
        | CallEvent::AudioCodecSourceIsFixed { .. } => (CallProblem::Codec, false),
        CallEvent::AudioReceptionStalled { .. } => (CallProblem::Stalled, false),
        _ => return None,
    })
}

impl Session {
    /// Chamadas tocando agora (para a tela aberta depois do aviso).
    pub fn calls_ringing(&self) -> Vec<CallOffer> {
        let mut b = book(&self.calls);
        b.prune();
        b.ringing.iter().map(|r| r.offer.clone()).collect()
    }

    /// Conversa e código da chamada em curso, se há.
    pub fn call_live(&self) -> Option<(String, String)> {
        book(&self.calls)
            .live
            .as_ref()
            .map(|l| (l.id.clone(), l.chat.clone()))
    }

    /// Reserva a vaga da chamada (uma por vez); nada se já há outra.
    fn claim(&self, id: &str, chat: &str) -> Option<Claim<'_>> {
        let mut b = book(&self.calls);
        if b.live.is_some() {
            return None;
        }
        b.live = Some(Live {
            id: id.to_owned(),
            chat: chat.to_owned(),
            handle: None,
            cancel: false,
            muted: false,
        });
        Some(Claim {
            calls: &self.calls,
            id: id.to_owned(),
            armed: true,
            offer: None,
        })
    }

    /// Atende com voz uma chamada individual que está tocando.
    pub async fn call_accept(&self, id: &str, audio: CallAudio) -> Result<CallOffer, String> {
        let ring = {
            let mut b = book(&self.calls);
            b.prune();
            match b.ringing.iter().find(|r| r.offer.id == id) {
                None => return Err("gone".into()),
                Some(r) if !r.offer.answerable() => return Err("notVoice".into()),
                Some(_) => {}
            }
            if b.live.is_some() {
                return Err("busy".into());
            }
            let ring = b.take(id).ok_or("gone")?;
            b.live = Some(Live {
                id: id.to_owned(),
                chat: ring.offer.chat.clone(),
                handle: None,
                cancel: false,
                muted: false,
            });
            ring
        };
        let claim = Claim {
            calls: &self.calls,
            id: id.to_owned(),
            armed: true,
            offer: Some(ring.offer.clone()),
        };
        let started = self
            .client
            .voip()
            .accept(&ring.call)
            .audio(audio.mic, audio.speaker)
            .start()
            .await;
        match started {
            Ok(handle) => {
                claim.keep();
                self.follow(id.to_owned(), handle, CallState::Connecting);
                Ok(ring.offer)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Liga com voz para uma conversa individual; devolve o código da
    /// chamada.
    pub async fn call_start(&self, chat: &str, audio: CallAudio) -> Result<String, String> {
        let jid: Jid = chat.parse().map_err(|_| "badChat".to_owned())?;
        if !matches!(jid.server, Server::Pn | Server::Lid) {
            return Err("badChat".into());
        }
        // A vaga fica com um código provisório até a biblioteca dar o real.
        // Sem o endereço da conversa no código provisório.
        let provisional = format!(
            "start:{}",
            START_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let claim = self.claim(&provisional, chat).ok_or("busy")?;
        let started = self
            .client
            .voip()
            .call(&jid)
            .audio(audio.mic, audio.speaker)
            .start()
            .await;
        match started {
            Ok(handle) => {
                let id = handle.call_id().to_owned();
                if let Some(l) = book(&self.calls)
                    .live
                    .as_mut()
                    .filter(|l| l.id == provisional)
                {
                    l.id.clone_from(&id);
                }
                claim.keep();
                self.follow(id.clone(), handle, CallState::Calling);
                Ok(id)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Recusa uma chamada que está tocando (R5).
    pub async fn call_reject(&self, id: &str) -> Result<CallOffer, String> {
        let ring = book(&self.calls).take(id).ok_or("gone")?;
        if let Err(e) = self.client.voip().reject(&ring.call).await {
            // Segue sem tocar aqui; o desfecho que vier ainda acha a oferta.
            book(&self.calls).remember(ring.offer);
            return Err(e.to_string());
        }
        Ok(ring.offer)
    }

    /// Desliga a chamada em curso; `false` se não havia. Ainda sendo
    /// montada, ela encerra assim que a biblioteca a entregar.
    pub async fn call_end(&self) -> bool {
        let handle = {
            let mut b = book(&self.calls);
            let Some(l) = b.live.as_mut() else {
                return false;
            };
            if l.handle.is_none() {
                l.cancel = true;
            }
            l.handle.clone()
        };
        if let Some(h) = handle {
            h.terminate().await;
        }
        true
    }

    /// Liga ou desliga o microfone da chamada em curso.
    pub async fn call_mute(&self, muted: bool) -> Result<(), String> {
        let handle = {
            let mut b = book(&self.calls);
            let l = b.live.as_mut().ok_or("gone")?;
            l.muted = muted;
            l.handle.clone()
        };
        // Ainda montando: vale quando a biblioteca entregar (`follow`).
        match handle {
            Some(h) => h.set_muted(muted).await.map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    /// Acompanha a chamada até terminar: situação, problemas e o fim.
    fn follow(&self, id: String, handle: CallHandle, first: CallState) {
        let (cancel, muted) = match book(&self.calls).live.as_mut().filter(|l| l.id == id) {
            Some(l) => {
                l.handle = Some(handle.clone());
                (l.cancel, l.muted)
            }
            None => (true, false),
        };
        let (calls, sink) = (self.calls.clone(), self.sink.clone());
        sink(WaEvent::CallState {
            id: id.clone(),
            state: first.clone(),
        });
        tokio::spawn(async move {
            if cancel {
                handle.terminate().await;
            } else if muted {
                let _ = handle.set_muted(true).await;
            }
            let mut events = handle.take_events();
            let mut shown = first;
            let mut talked = false;
            let mut problem = None;
            let mut tick = tokio::time::interval(Duration::from_millis(500));
            loop {
                let next = tokio::select! {
                    _ = handle.wait_ended() => break,
                    e = async {
                        match events.as_mut() {
                            Some(m) => m.recv().await.ok(),
                            None => std::future::pending().await,
                        }
                    } => match e {
                        Some(CallEvent::MediaConnected) => {
                            talked = true;
                            Some(CallState::Active)
                        }
                        Some(e) => match problem_of(&e) {
                            Some((p, true)) => {
                                problem = Some(p);
                                handle.terminate().await;
                                None
                            }
                            Some((p, false)) => Some(CallState::Trouble { problem: p }),
                            None => None,
                        },
                        None => {
                            events = None;
                            None
                        }
                    },
                    _ = tick.tick() => {
                        if handle.media_connected() {
                            talked = true;
                            Some(CallState::Active)
                        } else {
                            match handle.phase() {
                                Some(CallPhase::Calling) => Some(CallState::Calling),
                                Some(CallPhase::Ringing) => Some(CallState::Ringing),
                                Some(CallPhase::Connecting | CallPhase::Active) => {
                                    Some(CallState::Connecting)
                                }
                                _ => None,
                            }
                        }
                    }
                };
                // Um aviso (`Trouble`) aparece sempre; a situação, só quando muda.
                if let Some(state) = next {
                    let trouble = matches!(state, CallState::Trouble { .. });
                    if trouble || state != shown {
                        if !trouble {
                            shown = state.clone();
                        }
                        sink(WaEvent::CallState {
                            id: id.clone(),
                            state,
                        });
                    }
                }
            }
            {
                let mut b = book(&calls);
                if b.live.as_ref().is_some_and(|l| l.id == id) {
                    b.live = None;
                }
            }
            sink(WaEvent::CallState {
                id,
                state: CallState::Ended { talked, problem },
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use whatsapp_rust::wacore::types::call::{CallEndedElsewhere, MissedCall, MissedReason};

    const ANA_PN: &str = "5511987654321@s.whatsapp.net";
    const ANA_LID: &str = "123456789012345@lid";

    fn capture() -> (Sink, Arc<Mutex<Vec<WaEvent>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let sink: Sink = Arc::new(move |e| s.lock().unwrap().push(e));
        (sink, seen)
    }

    fn offer(id: &str, video: bool, group: Option<&str>, offline: bool) -> Event {
        let call = IncomingCall::builder()
            .from(
                format!("{}:3@lid", ANA_LID.trim_end_matches("@lid"))
                    .parse::<Jid>()
                    .unwrap(),
            )
            .stanza_id("S1".to_owned())
            .offline(offline)
            .timestamp(whatsapp_rust::wacore::time::from_secs(1_700_000_000).unwrap())
            .action(CallAction::Offer {
                call_id: id.to_owned(),
                call_creator: ANA_LID.parse().unwrap(),
                caller_pn: Some(ANA_PN.parse().unwrap()),
                caller_country_code: None,
                device_class: None,
                joinable: false,
                is_video: video,
                audio: Vec::new(),
                group_jid: group.map(|g| g.parse().unwrap()),
            })
            .build();
        Event::IncomingCall(Box::new(call))
    }

    #[test]
    fn offers_ring_once_and_carry_the_pair() {
        let calls: Calls = Arc::default();
        let (sink, seen) = capture();
        assert!(on_call(&offer("C1", false, None, false), &calls, &sink));
        // A mesma oferta de novo (reenvio do servidor) não toca outra vez.
        assert!(on_call(&offer("C1", false, None, false), &calls, &sink));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let WaEvent::CallRing(o) = &seen[0] else {
            panic!("{:?}", seen[0]);
        };
        assert_eq!(o.chat, ANA_PN);
        assert_eq!(o.lid.as_deref(), Some(ANA_LID));
        assert_eq!(o.ts, 1_700_000_000);
        assert!(o.answerable() && !o.offline);
        assert_eq!(book(&calls).ringing.len(), 1);
    }

    #[test]
    fn video_group_and_queued_offers() {
        let calls: Calls = Arc::default();
        let (sink, seen) = capture();
        on_call(&offer("V", true, None, false), &calls, &sink);
        on_call(
            &offer("G", false, Some("120363000000000001@g.us"), false),
            &calls,
            &sink,
        );
        on_call(&offer("Q", false, None, true), &calls, &sink);
        let seen = seen.lock().unwrap();
        let offers: Vec<&CallOffer> = seen
            .iter()
            .filter_map(|e| match e {
                WaEvent::CallRing(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(offers.len(), 3);
        assert!(offers[0].video && !offers[0].answerable());
        assert_eq!(offers[1].chat, "120363000000000001@g.us");
        assert!(offers[1].group && !offers[1].answerable());
        // Da fila: avisa (vira perdida), mas não fica tocando.
        assert!(offers[2].offline);
        let ringing: Vec<String> = book(&calls)
            .ringing
            .iter()
            .map(|r| r.offer.id.clone())
            .collect();
        assert_eq!(ringing, ["V", "G"]);
    }

    #[test]
    fn missed_and_elsewhere_stop_the_ring() {
        let calls: Calls = Arc::default();
        let (sink, seen) = capture();
        on_call(&offer("C1", false, None, false), &calls, &sink);
        on_call(&offer("C2", true, None, false), &calls, &sink);
        let ts = whatsapp_rust::wacore::time::from_secs(1_700_000_100).unwrap();
        let from: Jid = ANA_LID.parse().unwrap();
        on_call(
            &Event::MissedCall(MissedCall::new(
                from.clone(),
                "C1".into(),
                ts,
                MissedReason::Remote,
            )),
            &calls,
            &sink,
        );
        on_call(
            &Event::CallEndedElsewhere(CallEndedElsewhere::new(
                from.clone(),
                "C2".into(),
                ts,
                ElsewhereOutcome::Accepted,
            )),
            &calls,
            &sink,
        );
        // Perdida da fila (nunca tocou): conversa pelo remetente.
        on_call(
            &Event::MissedCall(MissedCall::new(
                from,
                "C3".into(),
                ts,
                MissedReason::Offline,
            )),
            &calls,
            &sink,
        );
        assert!(book(&calls).ringing.is_empty());
        let seen = seen.lock().unwrap();
        let gone: Vec<(String, String, bool, CallOutcome)> = seen
            .iter()
            .filter_map(|e| match e {
                WaEvent::CallGone { offer, outcome } => {
                    Some((offer.id.clone(), offer.chat.clone(), offer.video, *outcome))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            gone,
            [
                ("C1".into(), ANA_PN.into(), false, CallOutcome::Missed),
                (
                    "C2".into(),
                    ANA_PN.into(),
                    true,
                    CallOutcome::AnsweredElsewhere
                ),
                ("C3".into(), ANA_LID.into(), false, CallOutcome::Missed),
            ]
        );
    }

    #[test]
    fn expired_and_queued_offers_keep_their_kind() {
        let calls: Calls = Arc::default();
        let (sink, seen) = capture();
        // Vídeo que tocou até o prazo e a de voz da fila.
        on_call(&offer("V", true, None, false), &calls, &sink);
        on_call(&offer("Q", false, None, true), &calls, &sink);
        // Fila reenviada: não avisa de novo.
        on_call(&offer("Q", false, None, true), &calls, &sink);
        book(&calls).ringing[0].at -= Duration::from_secs(RING_SECS + 1);
        {
            let mut b = book(&calls);
            b.prune();
            assert!(b.ringing.is_empty() && b.past.len() == 2);
        }
        let ts = whatsapp_rust::wacore::time::from_secs(1_700_000_100).unwrap();
        let from: Jid = ANA_LID.parse().unwrap();
        for id in ["V", "Q"] {
            on_call(
                &Event::MissedCall(MissedCall::new(
                    from.clone(),
                    id.into(),
                    ts,
                    MissedReason::Remote,
                )),
                &calls,
                &sink,
            );
        }
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen.iter()
                .filter(|e| matches!(e, WaEvent::CallRing(_)))
                .count(),
            2
        );
        let gone: Vec<(String, String, bool, bool)> = seen
            .iter()
            .filter_map(|e| match e {
                WaEvent::CallGone { offer, .. } => Some((
                    offer.id.clone(),
                    offer.chat.clone(),
                    offer.video,
                    offer.offline,
                )),
                _ => None,
            })
            .collect();
        // O tipo e a conversa da oferta; a que tocou não volta a avisar.
        assert_eq!(
            gone,
            [
                ("V".into(), ANA_PN.into(), true, false),
                ("Q".into(), ANA_PN.into(), false, true),
            ]
        );
        assert!(book(&calls).past.is_empty());
    }

    #[test]
    fn a_notice_without_media_is_not_answerable() {
        let call = IncomingCall::builder()
            .from(ANA_LID.parse::<Jid>().unwrap())
            .stanza_id("S2".to_owned())
            .offline(false)
            .action(CallAction::OfferNotice {
                call_id: "N".into(),
                call_creator: ANA_LID.parse().unwrap(),
                is_video: false,
                is_group: false,
            })
            .build();
        let o = offer_of(&call).unwrap();
        assert!(o.notice && !o.answerable());
    }

    #[test]
    fn a_dropped_claim_frees_the_slot() {
        let calls = Calls::default();
        let claim_for = |id: &str| {
            book(&calls).live = Some(Live {
                id: id.to_owned(),
                chat: ANA_PN.to_owned(),
                handle: None,
                cancel: false,
                muted: false,
            });
            Claim {
                calls: &calls,
                id: id.to_owned(),
                armed: true,
                offer: None,
            }
        };
        // O pedido caiu (erro ou prazo do app): a vaga volta a ficar livre.
        drop(claim_for("A"));
        assert!(book(&calls).live.is_none());
        // A chamada saiu: a vaga fica com ela.
        claim_for("B").keep();
        assert_eq!(book(&calls).live.as_ref().map(|l| l.id.as_str()), Some("B"));
        // A guarda de outra chamada não solta a vaga desta.
        drop(Claim {
            calls: &calls,
            id: "A".into(),
            armed: true,
            offer: None,
        });
        assert!(book(&calls).live.is_some());
        // Atender caiu: a oferta volta a ser lembrada (a perdida a acha).
        book(&calls).live = None;
        let answered = CallOffer {
            id: "V".into(),
            chat: ANA_PN.into(),
            lid: None,
            video: false,
            group: false,
            offline: false,
            notice: false,
            ts: 1,
        };
        drop(Claim {
            calls: &calls,
            id: "V".into(),
            armed: true,
            offer: Some(answered.clone()),
        });
        assert_eq!(book(&calls).forget("V"), Some(answered));
    }

    #[test]
    fn the_book_keeps_few_and_forgets_old() {
        let calls: Calls = Arc::default();
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let sink: Sink = Arc::new(move |_| {
            c.fetch_add(1, Ordering::Relaxed);
        });
        for i in 0..(RING_MAX + 3) {
            on_call(&offer(&format!("C{i}"), false, None, false), &calls, &sink);
        }
        assert_eq!(count.load(Ordering::Relaxed), RING_MAX + 3);
        let b = book(&calls);
        assert_eq!(b.ringing.len(), RING_MAX);
        assert_eq!(b.ringing[0].offer.id, "C3");
    }

    #[test]
    fn states_and_outcomes_for_the_screen() {
        let s = serde_json::to_value(CallState::Ended {
            talked: true,
            problem: None,
        })
        .unwrap();
        assert_eq!(s, serde_json::json!({ "state": "ended", "talked": true }));
        let s = serde_json::to_value(CallState::Trouble {
            problem: CallProblem::Codec,
        })
        .unwrap();
        assert_eq!(
            s,
            serde_json::json!({ "state": "trouble", "problem": "codec" })
        );
        assert_eq!(
            serde_json::to_value(CallOutcome::AnsweredElsewhere).unwrap(),
            "answeredElsewhere"
        );
    }
}
