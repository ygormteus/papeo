//! Últimas salas por conta e geração do vigia. Só em memória. A busca
//! pode usar a amostra recente sem acordar o site nem repetir um GET.
use super::Room;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const REUSE: Duration = Duration::from_secs(15);
const RESEND: Duration = Duration::from_secs(120);
const MAX_ACCOUNTS: usize = 8;
const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy)]
pub struct Fetch {
    epoch: u64,
    generation: u64,
    started: Instant,
}

struct Sample {
    fetch: Fetch,
    updated: Instant,
    published: Instant,
    rooms: Vec<Room>,
}

#[derive(Default)]
pub struct RecentRooms {
    epoch: u64,
    samples: HashMap<String, Sample>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Obsolete,
    Unchanged,
    Publish,
}

impl RecentRooms {
    pub fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.samples.clear();
    }

    pub fn begin(&self, generation: u64, now: Instant) -> Fetch {
        Fetch {
            epoch: self.epoch,
            generation,
            started: now,
        }
    }

    pub fn get(&self, id: &str, fetch: Fetch, now: Instant) -> Option<&[Room]> {
        let latest = self.samples.get(id)?;
        (fetch.epoch == self.epoch
            && fetch.generation == latest.fetch.generation
            && now.saturating_duration_since(latest.updated) <= REUSE)
            .then_some(&latest.rooms)
    }

    /// Uma resposta anterior ao bloqueio, à troca de conta ou a outra leitura
    /// mais nova não atualiza a tela. Repete periodicamente para recuperar
    /// uma emissão perdida pela janela.
    pub fn accept(&mut self, id: &str, fetch: Fetch, rooms: &[Room], now: Instant) -> Outcome {
        if fetch.epoch != self.epoch {
            return Outcome::Obsolete;
        }
        if let Some(last) = self.samples.get_mut(id) {
            if last.fetch.started > fetch.started {
                return Outcome::Obsolete;
            }
            if last.fetch.generation == fetch.generation && last.rooms == rooms {
                last.fetch = fetch;
                last.updated = now;
                if now.saturating_duration_since(last.published) < RESEND {
                    return Outcome::Unchanged;
                }
                last.published = now;
                return Outcome::Publish;
            }
        }
        // Uma lista maior segue para a tela, mas não fica guardada.
        let size = std::mem::size_of_val(rooms)
            + rooms
                .iter()
                .map(|r| {
                    r.token.len()
                        + r.name.len()
                        + r.avatar_version.len()
                        + r.last
                            .as_ref()
                            .map_or(0, |last| last.author.len() + last.text.len())
                })
                .sum::<usize>();
        if size > MAX_BYTES {
            self.samples.remove(id);
            return Outcome::Publish;
        }
        if self.samples.len() >= MAX_ACCOUNTS && !self.samples.contains_key(id) {
            if let Some(oldest) = self
                .samples
                .iter()
                .min_by_key(|(_, sample)| sample.updated)
                .map(|(key, _)| key.clone())
            {
                self.samples.remove(&oldest);
            }
        }
        self.samples.insert(
            id.to_owned(),
            Sample {
                fetch,
                updated: now,
                published: now,
                rooms: rooms.to_vec(),
            },
        );
        Outcome::Publish
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Outcome::*;

    #[test]
    fn bound_to_generation_lock_freshness_and_event_recovery() {
        let mut c = RecentRooms::default();
        let t = Instant::now();
        let a = c.begin(1, t);
        let mut rooms = vec![Room::default()];
        assert_eq!(c.accept("a", a, &rooms, t), Publish);
        assert!(c.get("a", a, t + REUSE).is_some());
        assert!(c.get("b", a, t).is_none());
        assert!(c.get("a", c.begin(2, t), t).is_none());
        assert!(c.get("a", a, t + REUSE + Duration::from_secs(1)).is_none());
        assert_eq!(
            c.accept("a", c.begin(1, t + REUSE), &rooms, t + REUSE),
            Unchanged
        );
        assert_eq!(
            c.accept("a", c.begin(1, t + RESEND), &rooms, t + RESEND),
            Publish
        );
        rooms[0].unread = 1;
        assert_eq!(c.accept("a", a, &rooms, t + RESEND), Obsolete);
        assert_eq!(
            c.accept("a", c.begin(1, t + RESEND), &rooms, t + RESEND),
            Publish
        );
        c.clear();
        assert_eq!(c.accept("a", a, &rooms, t + RESEND), Obsolete);
        assert!(c.get("a", c.begin(1, t), t).is_none());
    }

    #[test]
    fn oversized_room_snapshots_never_enter_the_cache() {
        let mut c = RecentRooms::default();
        let t = Instant::now();
        for i in 0..=MAX_ACCOUNTS {
            let at = t + Duration::from_millis(i as u64);
            c.accept(&i.to_string(), c.begin(1, at), &[], at);
        }
        assert_eq!(c.samples.len(), MAX_ACCOUNTS);
        assert!(!c.samples.contains_key("0"));
        let big = Room {
            name: "x".repeat(MAX_BYTES),
            ..Room::default()
        };
        assert_eq!(c.accept("b", c.begin(1, t), &[big], t), Publish);
        assert!(!c.samples.contains_key("b"));
    }
}
