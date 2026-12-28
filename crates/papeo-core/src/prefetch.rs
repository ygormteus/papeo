//! Laço do adiantamento do e-mail sem rede (spec 42, R3/R6/R16; spec 49,
//! R8–R11). O app fornece a conexão e a guarda (`PrefetchHost`); aqui fica
//! a ordem das decisões, testada com o servidor IMAP falso.

use crate::mail::{ImapResult, Transport};
use crate::mail_offline::MAX_MESSAGE;
use crate::mailbox::{Filter, MessageView, Reader, Role};
use serde::Serialize;

/// Um passo do adiantamento (spec 49, R8–R11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefetchStep {
    /// Mensagens guardadas neste passo.
    pub saved: u32,
    /// De onde continuar (mensagens já percorridas, das mais novas);
    /// `None`: parou (cota ou teto cheios, fim da pasta, disco, ação da
    /// pessoa, conexão, bloqueio). A tela pede o próximo passo enquanto o
    /// leitor estiver à vista (R9).
    pub next: Option<u32>,
}

/// Resultado de guardar uma mensagem adiantada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Saved,
    /// Grande demais para guardar (spec 42, R6): segue para a próxima.
    Skipped,
    /// Cota, teto, disco (R10, R11) ou erro (cofre, disco): para.
    Stop,
}

/// O que o adiantamento precisa do app.
pub trait PrefetchHost<S: Transport> {
    /// Roda `f` com a conexão da conta só se ela estiver livre; ocupada,
    /// sem conexão ou com erro: `None` (spec 40, R8; spec 49, R9).
    fn with_idle<T>(&mut self, f: impl FnOnce(&mut Reader<S>) -> ImapResult<T>) -> Option<T>;
    /// UIDs já guardados da pasta nesta geração.
    fn stored(&mut self, folder: &str, validity: u32) -> Vec<u32>;
    /// A pessoa agiu, a opção saiu ou o app foi bloqueado (R16).
    fn interrupted(&mut self) -> bool;
    /// Espaço para uma mensagem de data `date` sem tirar nada (R10).
    fn room(&mut self, date: i64) -> u64;
    /// O padrão preserva a escrita imediata para guardas sem lotes.
    fn batch_size(&self) -> usize {
        1
    }
    fn put_batch(&mut self, folder: &str, validity: u32, batch: &[(MessageView, u64)]) -> Vec<Put>;
    /// Guarda os anexos de uma mensagem recém-guardada (`size`: tamanho
    /// dela no servidor).
    fn attachments(&mut self, folder: &str, validity: u32, view: &MessageView, size: u64);
}

/// Adianta uma página da Caixa de Entrada a partir das `skip` mais novas,
/// guardando as que ainda não estão (spec 49, R8): uma por vez, sem marcar
/// como lidas, só com a conexão livre e parando se a pessoa agir, a
/// conexão cair ou a cota encher (R9, R10).
pub fn prefetch_page<S: Transport, H: PrefetchHost<S>>(host: &mut H, skip: u32) -> PrefetchStep {
    let stop = PrefetchStep::default();
    let Some((inbox, page)) = host.with_idle(|r| {
        let inbox = r.role_path(Role::Inbox)?.unwrap_or_else(|| "INBOX".into());
        let page = r.list_from(&inbox, skip, "", Filter::All)?;
        Ok((inbox, page))
    }) else {
        return stop;
    };
    let Some(validity) = page.validity else {
        return stop;
    };
    let stored: std::collections::HashSet<_> = host.stored(&inbox, validity).into_iter().collect();
    let mut step = stop;
    let mut unseen = page
        .messages
        .iter()
        .filter(|m| !stored.contains(&m.uid))
        .peekable();
    // Lotes curtos, sem segurar a conexão durante a escrita nem o índice
    // durante a rede. A cota é conferida novamente para cada gravação.
    let limit = host.batch_size().clamp(1, 4);
    while let Some(first) = unseen.peek() {
        if host.interrupted() {
            return step;
        }
        let mut remaining = host.room(first.date);
        let mut batch = Vec::with_capacity(limit);
        let mut interrupted = false;
        while let Some(m) = unseen.peek() {
            let estimate = u64::from(m.size).min(MAX_MESSAGE);
            if estimate > remaining || remaining == 0 {
                break;
            }
            if !batch.is_empty() && host.interrupted() {
                interrupted = true;
                break;
            }
            let Some(mut opened) = host.with_idle(|r| {
                r.check_validity(&inbox, Some(validity), false)?;
                r.open_message(&inbox, m.uid, false, Some(m.size))
            }) else {
                interrupted = true;
                break;
            };
            if opened.view.date == 0 {
                opened.view.date = m.date;
            }
            remaining = remaining.saturating_sub(estimate);
            let with_files = !opened.view.attachments.is_empty();
            batch.push((opened.view, u64::from(m.size)));
            unseen.next();
            if batch.len() == limit || with_files {
                break;
            }
        }
        if batch.is_empty() {
            return step;
        }
        let outcomes = host.put_batch(&inbox, validity, &batch);
        if outcomes.len() != batch.len() {
            return step;
        }
        for ((view, size), result) in batch.into_iter().zip(outcomes) {
            match result {
                Put::Saved => {
                    step.saved += 1;
                    if !host.interrupted() {
                        host.attachments(&inbox, validity, &view, size);
                    }
                }
                Put::Skipped => {}
                Put::Stop => return step,
            }
        }
        if interrupted {
            return step;
        }
    }
    let seen = skip.saturating_add(page.messages.len() as u32);
    if !page.messages.is_empty() && seen < page.total {
        step.next = Some(seen);
    }
    step
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_imap::{FakeFolder, FakeImap, Fault};
    use crate::mailbox::PAGE_SIZE;
    use std::net::TcpStream;

    fn mail(n: u32, body: &str) -> Vec<u8> {
        format!(
            "From: r{n}@exemplo.test\r\nTo: pessoa@exemplo.test\r\nSubject: m {n}\r\n\
             Date: Tue, 1 Dec 2026 10:00:00 +0000\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
        )
        .into_bytes()
    }

    fn server(count: u32) -> FakeImap {
        let mut inbox = FakeFolder::new("INBOX", 7);
        for n in 1..=count {
            inbox.add(mail(n, "oi"), &[]);
        }
        FakeImap::start(vec![
            inbox,
            FakeFolder::new("Lixeira", 3).special("\\Trash"),
        ])
    }

    /// Guarda em memória com o comportamento do app que importa aqui.
    struct Host<'a> {
        server: &'a FakeImap,
        reader: Option<Reader<TcpStream>>,
        busy: bool,
        saved: Vec<u32>,
        stored: Vec<u32>,
        room: u64,
        /// `interrupted` responde `true` a partir desta chamada.
        interrupt_at: Option<usize>,
        checks: usize,
        put_result: Box<dyn FnMut(u32) -> Put + 'a>,
        /// Refaz a conexão depois de cada guardada.
        reconnect_after_put: bool,
        attachments: Vec<u32>,
        batch: usize,
        writes: usize,
    }

    impl<'a> Host<'a> {
        fn new(server: &'a FakeImap) -> Self {
            Self {
                server,
                reader: None,
                busy: false,
                saved: Vec::new(),
                stored: Vec::new(),
                room: u64::MAX,
                interrupt_at: None,
                checks: 0,
                put_result: Box::new(|_| Put::Saved),
                attachments: Vec::new(),
                batch: 1,
                writes: 0,
                reconnect_after_put: false,
            }
        }
    }

    impl PrefetchHost<TcpStream> for Host<'_> {
        fn with_idle<T>(
            &mut self,
            f: impl FnOnce(&mut Reader<TcpStream>) -> ImapResult<T>,
        ) -> Option<T> {
            if self.busy {
                return None;
            }
            let server = self.server;
            let reader = self.reader.get_or_insert_with(|| server.reader(false));
            let out = f(reader);
            // Como no app: erro de conexão descarta a conexão.
            if out.is_err() {
                self.reader = None;
            }
            out.ok()
        }
        fn stored(&mut self, folder: &str, validity: u32) -> Vec<u32> {
            assert_eq!((folder, validity), ("INBOX", 7));
            self.stored.clone()
        }
        fn interrupted(&mut self) -> bool {
            self.checks += 1;
            self.interrupt_at.is_some_and(|at| self.checks >= at)
        }
        fn room(&mut self, _date: i64) -> u64 {
            self.room
        }
        fn batch_size(&self) -> usize {
            self.batch
        }
        fn put_batch(
            &mut self,
            _folder: &str,
            _validity: u32,
            batch: &[(MessageView, u64)],
        ) -> Vec<Put> {
            self.writes += 1;
            batch
                .iter()
                .map(|(view, _)| {
                    let result = (self.put_result)(view.uid);
                    if result == Put::Saved {
                        self.saved.push(view.uid);
                        self.room = self.room.saturating_sub(view.text.len() as u64);
                    }
                    if self.reconnect_after_put {
                        self.reader = None;
                    }
                    result
                })
                .collect()
        }
        fn attachments(&mut self, _folder: &str, _validity: u32, view: &MessageView, _size: u64) {
            self.attachments.push(view.uid);
        }
    }

    fn opened(server: &FakeImap) -> Vec<String> {
        server.sent("UID FETCH")
    }

    #[test]
    fn saves_newest_first_without_marking_seen_and_skips_stored() {
        let server = server(5);
        let mut host = Host::new(&server);
        host.stored = vec![4];
        let step = prefetch_page(&mut host, 0);
        assert_eq!(
            step,
            PrefetchStep {
                saved: 4,
                next: None
            }
        );
        assert_eq!(host.saved, [5, 3, 2, 1]);
        assert_eq!(host.attachments, [5, 3, 2, 1]);
        // Só leitura sem marcar (spec 42, R3) e nada da já guardada.
        let fetched = opened(&server);
        assert!(
            fetched.iter().all(|c| c.contains("BODY.PEEK[]")),
            "{fetched:?}"
        );
        assert!(!fetched.iter().any(|c| c.starts_with("UID FETCH 4 ")));
        let state = server.state();
        assert!(state
            .folder("INBOX")
            .unwrap()
            .messages
            .iter()
            .all(|m| m.flags.is_empty()));
    }

    #[test]
    fn small_batches_share_index_without_changing_order() {
        let server = server(11);
        let mut host = Host::new(&server);
        host.batch = 4;
        assert_eq!(prefetch_page(&mut host, 0).saved, 11);
        assert_eq!(host.writes, 3);
        assert_eq!(host.saved, (1..=11).rev().collect::<Vec<_>>());
        assert_eq!(host.attachments, host.saved);
    }

    #[test]
    fn pages_until_the_end_of_the_folder() {
        let total = PAGE_SIZE + 10;
        let server = server(total);
        let mut host = Host::new(&server);
        let first = prefetch_page(&mut host, 0);
        assert_eq!(
            first,
            PrefetchStep {
                saved: PAGE_SIZE,
                next: Some(PAGE_SIZE)
            }
        );
        let second = prefetch_page(&mut host, PAGE_SIZE);
        assert_eq!(
            second,
            PrefetchStep {
                saved: 10,
                next: None
            }
        );
        let mut all = host.saved.clone();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len() as u32, total);
    }

    #[test]
    fn full_quota_stops_before_downloading() {
        let server = server(3);
        let mut host = Host::new(&server);
        host.room = 0;
        assert_eq!(prefetch_page(&mut host, 0), PrefetchStep::default());
        assert!(opened(&server).is_empty(), "nada baixado sem espaço (R10)");
    }

    #[test]
    fn room_runs_out_mid_page() {
        let server = server(3);
        let mut host = Host::new(&server);
        // Cabe uma: a guardada consome o espaço da seguinte.
        host.room = mail(3, "oi").len() as u64 + 1;
        let step = prefetch_page(&mut host, 0);
        assert_eq!(
            step,
            PrefetchStep {
                saved: 1,
                next: None
            }
        );
        assert_eq!(opened(&server).len(), 1);
    }

    #[test]
    fn stop_from_the_store_ends_the_step_and_skipped_goes_on() {
        let server = server(4);
        let mut host = Host::new(&server);
        host.put_result = Box::new(|uid| match uid {
            4 => Put::Skipped,
            2 => Put::Stop,
            _ => Put::Saved,
        });
        let step = prefetch_page(&mut host, 0);
        assert_eq!(
            step,
            PrefetchStep {
                saved: 1,
                next: None
            }
        );
        assert_eq!(host.saved, [3]);
        assert!(!opened(&server)
            .iter()
            .any(|c| c.starts_with("UID FETCH 1 ")));
    }

    #[test]
    fn interruption_stops_before_the_next_message() {
        let server = server(4);
        let mut host = Host::new(&server);
        // 1ª conferência (antes da 4) passa; a 2ª (antes dos anexos da 4)
        // já vê a pessoa agindo: não guarda anexos nem baixa a próxima.
        host.interrupt_at = Some(2);
        let step = prefetch_page(&mut host, 0);
        assert_eq!(
            step,
            PrefetchStep {
                saved: 1,
                next: None
            }
        );
        assert!(host.attachments.is_empty());
        assert_eq!(opened(&server).len(), 1);
    }

    #[test]
    fn busy_connection_does_nothing() {
        let server = server(2);
        let mut host = Host::new(&server);
        host.busy = true;
        assert_eq!(prefetch_page(&mut host, 0), PrefetchStep::default());
        assert!(server.state().log.is_empty());
    }

    #[test]
    fn recreated_folder_between_list_and_open_stops() {
        let server = server(3);
        let mut host = Host::new(&server);
        // Depois de guardar a 3, a pasta é recriada no servidor e a conexão
        // é refeita: a abertura da 2 vê a geração nova e para, sem baixar
        // (spec 42, R10).
        host.put_result = Box::new(|uid| {
            if uid == 3 {
                server.state().folder_mut("INBOX").unwrap().validity = 8;
            }
            Put::Saved
        });
        host.reconnect_after_put = true;
        let step = prefetch_page(&mut host, 0);
        assert_eq!(
            step,
            PrefetchStep {
                saved: 1,
                next: None
            }
        );
        assert_eq!(host.saved, [3]);
        assert!(!opened(&server)
            .iter()
            .any(|c| c.starts_with("UID FETCH 2 ")));
    }

    #[test]
    fn dropped_connection_keeps_what_was_saved() {
        let server = server(3);
        let mut host = Host::new(&server);
        server.fail_on("UID FETCH 2 ", Fault::Drop);
        let step = prefetch_page(&mut host, 0);
        assert_eq!(
            step,
            PrefetchStep {
                saved: 1,
                next: None
            }
        );
        assert_eq!(host.saved, [3]);
        assert!(host.reader.is_none(), "conexão caída é descartada");
    }

    #[test]
    fn refused_folder_is_not_prefetched() {
        let server = server(2);
        let mut host = Host::new(&server);
        server.fail_on("SELECT", Fault::No("sem pasta".into()));
        assert_eq!(prefetch_page(&mut host, 0), PrefetchStep::default());
    }
}
