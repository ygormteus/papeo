//! Criar, renomear, excluir e esvaziar pastas (spec 73). O papel e o
//! conteúdo da pasta são conferidos no servidor na hora, não na lista que a
//! tela mostrava.
use super::*;

/// Tamanho máximo do nome de uma pasta, em caracteres.
pub const FOLDER_NAME_MAX: usize = 100;
/// Mensagens por comando ao mover ou apagar uma pasta inteira.
const CHUNK: usize = 500;
/// Caminho no servidor: o mesmo teto da pasta de uma regra, que some com um
/// caminho maior.
pub const FOLDER_PATH_MAX: usize = 500;

/// O que "Esvaziar" vai apagar: contado antes de perguntar à pessoa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Emptying {
    pub count: u32,
    /// Maior UID contado: o que chegar depois fica.
    pub last: u32,
    pub validity: Option<u32>,
}

/// Pasta renomeada: o que ficava em `from` (e dentro dela) está em `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub from: String,
    pub to: String,
    /// Separador da conta; `None`: sem hierarquia.
    pub delimiter: Option<char>,
}

impl Renamed {
    /// Caminho novo de `path`, se ele era a pasta ou estava dentro dela.
    pub fn apply(&self, path: &str) -> Option<String> {
        if path == self.from {
            return Some(self.to.clone());
        }
        let rest = path.strip_prefix(self.from.as_str())?;
        rest.starts_with(self.delimiter?)
            .then(|| format!("{}{rest}", self.to))
    }
}

/// Codifica um nome de pasta em UTF-7 modificado (RFC 3501, 5.1.3).
pub fn encode_mutf7(name: &str) -> String {
    use base64::Engine;
    fn flush(out: &mut String, units: &mut Vec<u8>) {
        if units.is_empty() {
            return;
        }
        let code = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&*units);
        out.push('&');
        out.push_str(&code.replace('/', ","));
        out.push('-');
        units.clear();
    }
    let mut out = String::new();
    let mut units = Vec::new();
    for c in name.chars() {
        if (' '..='~').contains(&c) {
            flush(&mut out, &mut units);
            out.push(c);
            if c == '&' {
                out.push('-');
            }
        } else {
            let mut buf = [0u16; 2];
            for unit in c.encode_utf16(&mut buf) {
                units.extend(unit.to_be_bytes());
            }
        }
    }
    flush(&mut out, &mut units);
    out
}

fn refuse<T>(text: &str) -> ImapResult<T> {
    Err(ImapError::Rejected(text.to_owned()))
}

/// Nome digitado pela pessoa, sem espaços nas pontas (R2).
fn clean_name(name: &str, delimiter: Option<char>) -> ImapResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return refuse(tr("Escreva o nome da pasta."));
    }
    if name.chars().count() > FOLDER_NAME_MAX {
        return refuse(tr("Nome de pasta comprido demais."));
    }
    if let Some(c) = name
        .chars()
        .find(|c| c.is_control() || matches!(c, '*' | '%') || Some(*c) == delimiter)
    {
        return Err(ImapError::Rejected(if c.is_control() {
            tr("Nome de pasta inválido.").to_owned()
        } else {
            trf("O nome da pasta não pode ter “{sinal}”.", &[("sinal", &c)])
        }));
    }
    Ok(name.to_owned())
}

/// Já existe uma pasta com este caminho? Sem diferenciar maiúsculas: muitos
/// servidores tratam como a mesma.
fn taken(folders: &[Folder], path: &str, except: Option<&str>) -> bool {
    let wanted = decode_mutf7(path).to_lowercase();
    folders
        .iter()
        .filter(|f| Some(f.path.as_str()) != except)
        .any(|f| decode_mutf7(&f.path).to_lowercase() == wanted)
}

impl<S: Transport> Reader<S> {
    /// Separador de pastas da conta (`LIST "" ""`).
    ///
    /// Servidor que não responde a isso: o das próprias pastas. Achar que não
    /// há separador levaria uma subpasta à raiz.
    fn delimiter(&mut self) -> ImapResult<Option<char>> {
        for ask in ["LIST \"\" \"\"", "LIST \"\" \"*\""] {
            let responses = self.imap.command(vec![Part::Text(ask.into())])?;
            let told = responses.iter().find_map(|r| {
                let toks = tokens(r);
                let [Tok::List(_), delimiter, ..] = untagged(&toks, "LIST")? else {
                    return None;
                };
                Some(delimiter.text().and_then(|d| d.chars().next()))
            });
            if let Some(delimiter) = told {
                return Ok(delimiter);
            }
        }
        Ok(None)
    }

    /// Comando com um ou dois nomes de pasta.
    fn on_paths(&mut self, verb: &str, paths: &[&str]) -> ImapResult<()> {
        let mut parts = vec![Part::Text(verb.into())];
        for path in paths {
            check_path(path)?;
            push_string(&mut parts, path);
        }
        self.imap.command(parts).map(|_| ())
    }

    /// Outros programas só mostram pastas assinadas. Melhor esforço: nem a
    /// recusa nem a queda da conexão desfazem o que já deu certo (quem
    /// renomeou precisa saber, para as regras acompanharem).
    fn subscribe(&mut self, verb: &str, path: &str) -> bool {
        !matches!(self.on_paths(verb, &[path]), Err(ImapError::Io(_)))
    }

    /// Pasta comum relida do servidor (R5).
    fn plain_folder(&mut self, path: &str) -> ImapResult<Vec<Folder>> {
        let folders = self.folders(true)?;
        match folders.iter().find(|f| f.path == path) {
            None => refuse(tr("Pasta não encontrada.")),
            // No Gmail, `[Gmail]/Importante` e outras não têm papel.
            Some(f)
                if f.role.is_some()
                    || (self.gmail
                        && (path.starts_with("[Gmail]") || path.starts_with("[Google Mail]"))) =>
            {
                refuse(tr("Esta pasta é do provedor de e-mail e não pode mudar."))
            }
            Some(_) => Ok(folders),
        }
    }

    /// Cria uma pasta na raiz ou dentro de `parent` e devolve o caminho (R1).
    pub fn create_folder(&mut self, parent: Option<&str>, name: &str) -> ImapResult<String> {
        let delimiter = self.delimiter()?;
        let name = clean_name(name, delimiter)?;
        let folders = self.folders(true)?;
        let encoded = encode_mutf7(&name);
        let path = match (parent, delimiter) {
            (Some(parent), Some(d)) => {
                if !folders.iter().any(|f| f.path == parent) {
                    return refuse(tr("Pasta não encontrada."));
                }
                format!("{parent}{d}{encoded}")
            }
            (Some(_), None) => return refuse(tr("Este provedor não aceita subpastas.")),
            (None, Some(d)) => {
                // Alguns servidores guardam tudo dentro de INBOX.
                let prefix = format!("INBOX{d}");
                let mut others = folders
                    .iter()
                    .filter(|f| f.role != Some(Role::Inbox))
                    .peekable();
                let nested = others.peek().is_some()
                    && others.all(|f| {
                        f.path
                            .get(..prefix.len())
                            .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
                    });
                if nested {
                    format!("{prefix}{encoded}")
                } else {
                    encoded
                }
            }
            (None, None) => encoded,
        };
        if path.len() > FOLDER_PATH_MAX {
            return refuse(tr("Nome de pasta comprido demais."));
        }
        if taken(&folders, &path, None) {
            return refuse(tr("Já existe uma pasta com este nome."));
        }
        self.on_paths("CREATE", &[&path])?;
        self.folders = None;
        self.subscribe("SUBSCRIBE", &path);
        Ok(path)
    }

    /// Troca o último nome da pasta; as de dentro vão junto (R3). `asked`: o
    /// que foi pedido ao servidor, também se a resposta se perder (R8).
    pub fn rename_folder(
        &mut self,
        path: &str,
        name: &str,
        asked: &mut Option<Renamed>,
    ) -> ImapResult<Renamed> {
        let delimiter = self.delimiter()?;
        let name = clean_name(name, delimiter)?;
        let folders = self.plain_folder(path)?;
        let encoded = encode_mutf7(&name);
        let to = match delimiter.and_then(|d| path.rfind(d)) {
            Some(at) => format!("{}{encoded}", &path[..=at]),
            None => encoded,
        };
        let done = Renamed {
            from: path.to_owned(),
            to,
            delimiter,
        };
        if done.to == path {
            return Ok(done);
        }
        // Uma pasta especial dentro dela mudaria de lugar para os outros
        // programas.
        if folders
            .iter()
            .any(|f| f.role.is_some() && done.apply(&f.path).is_some())
        {
            return refuse(tr("Há uma pasta do provedor dentro desta."));
        }
        if folders
            .iter()
            .filter_map(|f| done.apply(&f.path))
            .any(|p| p.len() > FOLDER_PATH_MAX)
        {
            return refuse(tr("Nome de pasta comprido demais."));
        }
        if taken(&folders, &done.to, Some(path)) {
            return refuse(tr("Já existe uma pasta com este nome."));
        }
        self.selected = None;
        *asked = Some(done.clone());
        self.on_paths("RENAME", &[path, &done.to])?;
        self.folders = None;
        for f in folders {
            if let Some(new) = done.apply(&f.path) {
                // Conexão caída: insistir só atrasaria a resposta.
                if !(self.subscribe("UNSUBSCRIBE", &f.path) && self.subscribe("SUBSCRIBE", &new)) {
                    break;
                }
            }
        }
        Ok(done)
    }

    /// A resposta do `RENAME` se perdeu: ele aconteceu? `to` estava livre
    /// antes do pedido.
    pub fn was_renamed(&mut self, asked: &Renamed) -> ImapResult<bool> {
        let folders = self.folders(true)?;
        let has = |path: &str| folders.iter().any(|f| f.path == path);
        Ok(!has(&asked.from) && has(&asked.to))
    }

    /// Apaga para sempre `uids` da pasta aberta e confere que saíram.
    fn purge(&mut self, uids: &[u32], touched: &mut bool) -> ImapResult<()> {
        let mine: HashSet<u32> = uids.iter().copied().collect();
        if self.has_cap("UIDPLUS") {
            for chunk in uids.chunks(CHUNK) {
                *touched = true;
                self.expunge(&uid_set(chunk))?;
            }
        } else if !uids.is_empty() {
            // `EXPUNGE` leva tudo o que está marcado na pasta: com mensagens
            // marcadas por outro programa, nem começa.
            self.only_mine_marked(&mine)?;
            for chunk in uids.chunks(CHUNK) {
                *touched = true;
                self.imap.command(vec![Part::Text(format!(
                    "UID STORE {} +FLAGS.SILENT (\\Deleted)",
                    uid_set(chunk)
                ))])?;
            }
            self.only_mine_marked(&mine)?;
            self.imap.command(vec![Part::Text("EXPUNGE".into())])?;
        }
        if self.all_uids()?.iter().any(|u| mine.contains(u)) {
            return refuse(tr("Nem todas as mensagens saíram. Tente de novo."));
        }
        Ok(())
    }

    fn only_mine_marked(&mut self, mine: &HashSet<u32>) -> ImapResult<()> {
        let marked = self.search_criteria(vec![Part::Text("UID SEARCH DELETED".into())])?;
        if marked.iter().all(|u| mine.contains(u)) {
            Ok(())
        } else {
            refuse(tr(
                "Outro programa está apagando mensagens desta pasta. Tente de novo.",
            ))
        }
    }

    /// UIDs de todas as mensagens da pasta aberta.
    fn all_uids(&mut self) -> ImapResult<Vec<u32>> {
        self.search_criteria(vec![Part::Text("UID SEARCH ALL".into())])
    }

    /// Exclui uma pasta comum (R4, R5). As mensagens vão antes para a
    /// Lixeira; no Gmail, a pasta é um marcador, e elas já estão em Todos os
    /// e-mails (levá-las à Lixeira as apagaria de verdade). `touched`: algo
    /// já pode ter mudado no servidor, mesmo com erro.
    pub fn delete_folder(&mut self, path: &str, touched: &mut bool) -> ImapResult<()> {
        let folders = self.plain_folder(path)?;
        if let Some(d) = self.delimiter()? {
            // Pelo servidor: a lista não traz as pastas que só agrupam.
            let mut parts = vec![Part::Text("LIST \"\"".into())];
            push_string(&mut parts, &format!("{path}{d}*"));
            let prefix = format!("{path}{d}");
            let inside = self.imap.command(parts)?.iter().any(|r| {
                let toks = tokens(r);
                matches!(untagged(&toks, "LIST"), Some([Tok::List(_), _, name, ..])
                    if name.text().is_some_and(|n| n.starts_with(&prefix)))
            });
            if inside {
                return refuse(tr("Exclua antes as pastas que estão dentro desta."));
            }
        }
        if !self.gmail && self.select(path)? > 0 {
            let Some(trash) = folders.iter().find(|f| f.role == Some(Role::Trash)) else {
                return refuse(tr(
                    "Esta conta não tem Lixeira. Esvazie a pasta antes de excluir.",
                ));
            };
            let uids = self.all_uids()?;
            let whole = !self.has_cap("MOVE") && !self.has_cap("UIDPLUS");
            for chunk in uids.chunks(CHUNK) {
                *touched = true;
                if whole {
                    self.transfer(path, chunk, &trash.path)?;
                } else {
                    self.moved(path, chunk, &trash.path)?;
                }
            }
            // Um expurgo só: por lote, um barraria o outro.
            if whole {
                self.purge(&uids, touched)?;
            }
            // Só uma pasta vazia pode ser excluída (R8).
            if self.select(path)? > 0 {
                return refuse(tr(
                    "Ainda há mensagens na pasta. Ela não foi excluída; tente de novo.",
                ));
            }
        }
        // Alguns servidores recusam excluir a pasta aberta.
        let inbox = folders
            .iter()
            .find(|f| f.role == Some(Role::Inbox))
            .map_or("INBOX", |f| f.path.as_str());
        self.select(inbox)?;
        *touched = true;
        self.on_paths("DELETE", &[path])?;
        self.folders = None;
        self.subscribe("UNSUBSCRIBE", path);
        Ok(())
    }

    /// Lixeira ou Spam, pelo papel no servidor (R6).
    fn disposable(&mut self, path: &str) -> ImapResult<()> {
        let ok = self
            .folders(true)?
            .iter()
            .any(|f| f.path == path && matches!(f.role, Some(Role::Trash | Role::Junk)));
        if ok {
            Ok(())
        } else {
            refuse(tr("Só a Lixeira e o Spam podem ser esvaziados."))
        }
    }

    /// Quantas mensagens "Esvaziar" apagaria agora. Não muda nada.
    pub fn emptying(&mut self, path: &str) -> ImapResult<Emptying> {
        self.disposable(path)?;
        let exists = self.select(path)?;
        let validity = self.selected.as_ref().and_then(|s| s.validity);
        let uids = if exists == 0 {
            Vec::new()
        } else {
            self.all_uids()?
        };
        Ok(Emptying {
            count: uids.len() as u32,
            last: uids.iter().copied().max().unwrap_or(0),
            validity,
        })
    }

    /// Apaga para sempre o que `seen` contou; o que chegou depois fica (R6).
    /// `touched` como em `delete_folder`.
    pub fn empty_folder(
        &mut self,
        path: &str,
        seen: &Emptying,
        touched: &mut bool,
    ) -> ImapResult<()> {
        self.disposable(path)?;
        self.check_validity(path, seen.validity, true)?;
        let uids: Vec<u32> = self
            .all_uids()?
            .into_iter()
            .filter(|u| *u <= seen.last)
            .collect();
        self.purge(&uids, touched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_imap::{FakeFolder, FakeImap, Fault};

    fn server() -> FakeImap {
        let mut inbox = FakeFolder::new("INBOX", 1);
        inbox.add("Subject: a\r\n\r\na", &[]);
        let mut clients = FakeFolder::new("Clientes", 2);
        clients.add("Subject: b\r\n\r\nb", &[]);
        clients.add("Subject: c\r\n\r\nc", &["\\Seen"]);
        FakeImap::start(vec![
            inbox,
            FakeFolder::new("Lixeira", 3).special("\\Trash"),
            FakeFolder::new("Spam", 4).special("\\Junk"),
            clients,
            FakeFolder::new("Clientes/2026", 5),
        ])
    }

    fn count(server: &FakeImap, path: &str) -> Option<usize> {
        server.state().folder(path).map(|f| f.messages.len())
    }

    fn refused<T: std::fmt::Debug>(result: ImapResult<T>) -> String {
        match result {
            Err(ImapError::Rejected(text)) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn folder_names_survive_the_encoding() {
        for name in [
            "Clientes",
            "Ações & Cia",
            "日本語",
            "a&b",
            "~",
            "😀 fim",
            "São/x",
        ] {
            let raw = encode_mutf7(name);
            assert!(raw.is_ascii(), "{raw}");
            assert_eq!(decode_mutf7(&raw), name);
        }
        assert_eq!(encode_mutf7("Entw&rfe ü"), "Entw&-rfe &APw-");
    }

    #[test]
    fn creates_at_the_root_and_inside_another() {
        let server = server();
        let mut r = server.reader(false);
        assert_eq!(r.create_folder(None, "  Ações ").unwrap(), "A&AOcA9Q-es");
        assert_eq!(
            r.create_folder(Some("Clientes"), "Novos").unwrap(),
            "Clientes/Novos"
        );
        let names: Vec<String> = r
            .folders(false)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert!(names.contains(&"Ações".to_owned()) && names.contains(&"Novos".to_owned()));
        assert_eq!(server.sent("SUBSCRIBE").len(), 2);
    }

    /// Nada inválido chega ao servidor (R2).
    #[test]
    fn bad_names_never_reach_the_server() {
        let server = server();
        let mut r = server.reader(false);
        let long = "a".repeat(FOLDER_NAME_MAX + 1);
        for name in [
            "", "  ", "a/b", "a*", "10%", "a\r\nb", "clientes", "inbox", &long,
        ] {
            refused(r.create_folder(None, name));
            refused(
                r.rename_folder("Clientes/2026", name, &mut None)
                    .and_then(|done| {
                        // Dentro de Clientes, "clientes" e "inbox" são nomes livres.
                        assert!(["clientes", "inbox"].contains(&name), "{done:?}");
                        r.rename_folder(&done.to, "2026", &mut None)?;
                        refuse::<()>("ok")
                    }),
            );
        }
        refused(r.create_folder(Some("Sumiu"), "a"));
        assert!(server.sent("CREATE").is_empty());
    }

    /// Servidor que guarda tudo dentro de INBOX.
    #[test]
    fn follows_the_inbox_prefix() {
        let server = FakeImap::start(vec![
            FakeFolder::new("INBOX", 1),
            FakeFolder::new("INBOX/Sent", 2).special("\\Sent"),
        ]);
        let mut r = server.reader(false);
        assert_eq!(r.create_folder(None, "Notas").unwrap(), "INBOX/Notas");
    }

    #[test]
    fn renaming_takes_what_is_inside() {
        let server = server();
        let mut r = server.reader(false);
        let done = r.rename_folder("Clientes", "Contas", &mut None).unwrap();
        assert_eq!(done.apply("Clientes").as_deref(), Some("Contas"));
        assert_eq!(done.apply("Clientes/2026").as_deref(), Some("Contas/2026"));
        assert_eq!(done.apply("Clientes antigos"), None);
        assert_eq!(count(&server, "Contas"), Some(2));
        assert_eq!(count(&server, "Contas/2026"), Some(0));
        // Só mudar maiúsculas é permitido.
        r.rename_folder("Contas", "CONTAS", &mut None).unwrap();
        refused(r.rename_folder("Lixeira", "Lixo", &mut None));
        refused(r.rename_folder("INBOX", "Entrada", &mut None));
    }

    #[test]
    fn deleting_moves_the_mail_to_the_trash_first() {
        let server = server();
        let mut r = server.reader(false);
        // Com subpasta: nada muda.
        refused(r.delete_folder("Clientes", &mut false));
        assert_eq!(count(&server, "Clientes"), Some(2));
        r.delete_folder("Clientes/2026", &mut false).unwrap();
        r.delete_folder("Clientes", &mut false).unwrap();
        assert_eq!(count(&server, "Clientes"), None);
        assert_eq!(count(&server, "Lixeira"), Some(2));
        for path in ["INBOX", "Lixeira", "Spam", "Sumiu"] {
            refused(r.delete_folder(path, &mut false));
        }
        assert_eq!(server.sent("DELETE").len(), 2);
    }

    /// Queda ou recusa ao mover: a pasta com mensagens continua (R8).
    #[test]
    fn a_failed_move_keeps_the_folder() {
        for fault in [Fault::Drop, Fault::No("[OVERQUOTA] cheia".into())] {
            let server = server();
            let mut r = server.reader(false);
            r.delete_folder("Clientes/2026", &mut false).unwrap();
            server.fail_on("UID MOVE", fault);
            r.delete_folder("Clientes", &mut false).unwrap_err();
            assert_eq!(count(&server, "Clientes"), Some(2));
            assert_eq!(server.sent("DELETE").len(), 1);
        }
    }

    /// No Gmail, levar à Lixeira apagaria a mensagem de todos os marcadores.
    #[test]
    fn a_gmail_label_leaves_without_touching_the_mail() {
        let server = server();
        let mut r = server.reader(true);
        r.delete_folder("Clientes/2026", &mut false).unwrap();
        r.delete_folder("Clientes", &mut false).unwrap();
        assert_eq!(count(&server, "Lixeira"), Some(0));
        assert!(server.sent("UID MOVE").is_empty());
    }

    #[test]
    fn without_a_trash_only_an_empty_folder_leaves() {
        let mut full = FakeFolder::new("Cheia", 2);
        full.add("Subject: b\r\n\r\nb", &[]);
        let server = FakeImap::start(vec![
            FakeFolder::new("INBOX", 1),
            full,
            FakeFolder::new("Vazia", 3),
        ]);
        let mut r = server.reader(false);
        refused(r.delete_folder("Cheia", &mut false));
        assert_eq!(count(&server, "Cheia"), Some(1));
        r.delete_folder("Vazia", &mut false).unwrap();
    }

    #[test]
    fn emptying_spares_what_arrived_later() {
        let server = server();
        for _ in 0..3 {
            server
                .state()
                .folder_mut("Lixeira")
                .unwrap()
                .add("Subject: x\r\n\r\nx", &[]);
        }
        let mut r = server.reader(false);
        let seen = r.emptying("Lixeira").unwrap();
        assert_eq!((seen.count, seen.last), (3, 3));
        assert_eq!(count(&server, "Lixeira"), Some(3));
        server
            .state()
            .folder_mut("Lixeira")
            .unwrap()
            .add("Subject: novo\r\n\r\nn", &[]);
        r.empty_folder("Lixeira", &seen, &mut false).unwrap();
        assert_eq!(count(&server, "Lixeira"), Some(1));
        assert!(server
            .state()
            .folder("Lixeira")
            .unwrap()
            .message(4)
            .is_some());
    }

    #[test]
    fn only_trash_and_spam_can_be_emptied() {
        let server = server();
        let mut r = server.reader(false);
        let all = Emptying {
            count: 9,
            last: 99,
            validity: Some(1),
        };
        for path in ["INBOX", "Clientes", "Sumiu"] {
            refused(r.emptying(path));
            refused(r.empty_folder(path, &all, &mut false));
        }
        // Pasta recriada no servidor desde a contagem.
        assert!(matches!(
            r.empty_folder("Spam", &all, &mut false),
            Err(ImapError::Stale)
        ));
        assert!(server.sent("UID STORE").is_empty());
    }

    fn plain_server(clients: usize) -> FakeImap {
        let mut full = FakeFolder::new("Clientes", 2);
        for _ in 0..clients {
            full.add("Subject: b\r\n\r\nb", &[]);
        }
        let server = FakeImap::start(vec![
            FakeFolder::new("INBOX", 1),
            FakeFolder::new("Lixeira", 3).special("\\Trash"),
            full,
        ]);
        server
            .state()
            .caps
            .retain(|c| c != "MOVE" && c != "UIDPLUS");
        server
    }

    /// Mais de um lote, com uma já marcada no segundo, sem `UIDPLUS`.
    #[test]
    fn without_uidplus_the_batches_leave_together() {
        let server = plain_server(CHUNK + 20);
        server
            .state()
            .folder_mut("Clientes")
            .unwrap()
            .add("Subject: m\r\n\r\nm", &["\\Deleted"]);
        let mut r = server.reader(false);
        r.delete_folder("Clientes", &mut false).unwrap();
        assert_eq!(count(&server, "Clientes"), None);
        assert_eq!(count(&server, "Lixeira"), Some(CHUNK + 21));
        let seen = r.emptying("Lixeira").unwrap();
        // Marcada por outro programa depois da contagem: nada sai, e avisa.
        server
            .state()
            .folder_mut("Lixeira")
            .unwrap()
            .add("Subject: o\r\n\r\no", &["\\Deleted"]);
        let mut touched = false;
        refused(r.empty_folder("Lixeira", &seen, &mut touched));
        assert!(!touched);
        assert_eq!(count(&server, "Lixeira"), Some(CHUNK + 22));
        let seen = r.emptying("Lixeira").unwrap();
        r.empty_folder("Lixeira", &seen, &mut touched).unwrap();
        assert!(touched);
        assert_eq!(count(&server, "Lixeira"), Some(0));
    }

    /// Só o que mexeu no servidor invalida as cópias locais.
    #[test]
    fn a_refusal_touches_nothing() {
        let server = server();
        let mut r = server.reader(false);
        let mut touched = false;
        refused(r.delete_folder("Clientes", &mut touched));
        assert!(!touched);
        r.delete_folder("Clientes/2026", &mut touched).unwrap();
        assert!(touched);
    }

    #[test]
    fn a_lost_answer_is_checked_on_the_server() {
        let server = server();
        let mut r = server.reader(false);
        let mut asked = None;
        r.rename_folder("Clientes", "Contas", &mut asked).unwrap();
        let asked = asked.unwrap();
        assert!(r.was_renamed(&asked).unwrap());
        r.rename_folder("Contas", "Clientes", &mut None).unwrap();
        assert!(!r.was_renamed(&asked).unwrap());
    }

    #[test]
    fn a_path_too_long_for_a_rule_is_refused() {
        let server = server();
        let mut r = server.reader(false);
        // 100 caracteres, 300 bytes no servidor: cabe uma vez, não duas.
        let long = "éa".repeat(50);
        let outer = r.create_folder(None, &long).unwrap();
        refused(r.create_folder(Some(&outer), &long));
        // O que está dentro também precisa caber no nome novo.
        r.create_folder(Some("Clientes"), &long).unwrap();
        refused(r.rename_folder("Clientes", &long.replace('é', "ã"), &mut None));
        assert!(server.sent("RENAME").is_empty());
    }

    #[test]
    fn gmail_system_labels_do_not_change() {
        let server = FakeImap::start(vec![
            FakeFolder::new("INBOX", 1),
            FakeFolder::new("[Gmail]/Importante", 2),
        ]);
        let mut r = server.reader(true);
        refused(r.delete_folder("[Gmail]/Importante", &mut false));
        refused(r.rename_folder("[Gmail]/Importante", "x", &mut None));
    }
}
