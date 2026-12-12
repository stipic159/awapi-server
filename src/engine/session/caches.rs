use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use whatsapp_rust::Jid;
use whatsapp_rust::protobuf::Message as ProtoMessage;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::PresenceEntryDto;

#[derive(Clone)]
pub(crate) struct CachedQuote {
    pub(crate) sender_jid: Jid,
    pub(crate) chat_jid: Jid,
    pub(crate) message: Arc<wa::Message>,
}

pub(crate) struct QuoteCache {
    limit: usize,
    order: VecDeque<String>,
    entries: HashMap<String, CachedQuote>,
}

impl QuoteCache {
    pub(crate) fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        if limit == 0 {
            self.order.clear();
            self.order.shrink_to_fit();
            self.entries.clear();
            self.entries.shrink_to_fit();
            return;
        }
        while self.entries.len() > limit {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    pub(crate) fn insert(&mut self, id: String, quote: CachedQuote) {
        if self.limit == 0 {
            return;
        }
        if !self.entries.contains_key(&id) {
            while self.entries.len() >= self.limit {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                self.entries.remove(&oldest);
            }
            self.order.push_back(id.clone());
        }
        self.entries.insert(id, quote);
    }

    pub(crate) fn get(&self, id: &str) -> Option<&CachedQuote> {
        self.entries.get(id)
    }

    pub(crate) fn memory_stats(&self) -> (usize, usize) {
        let entry_bytes: usize = self
            .entries
            .iter()
            .map(|(id, q)| {
                id.capacity()
                    + std::mem::size_of::<CachedQuote>()
                    + std::mem::size_of::<wa::Message>()
                    + q.message.encoded_len() as usize
            })
            .sum();
        let overhead = self.entries.capacity()
            * (std::mem::size_of::<String>() + std::mem::size_of::<CachedQuote>() + 8)
            + self.order.capacity() * std::mem::size_of::<String>();
        (self.entries.len(), entry_bytes + overhead)
    }
}

pub(crate) struct PresenceCache {
    limit: usize,
    order: VecDeque<String>,
    entries: HashMap<String, PresenceEntryDto>,
}

impl PresenceCache {
    pub(crate) fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        if limit == 0 {
            self.clear_and_shrink();
            return;
        }
        while self.entries.len() > limit {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    pub(crate) fn insert(&mut self, jid: String, entry: PresenceEntryDto) {
        if self.limit == 0 {
            return;
        }
        if !self.entries.contains_key(&jid) {
            while self.entries.len() >= self.limit {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                self.entries.remove(&oldest);
            }
            self.order.push_back(jid.clone());
        }
        self.entries.insert(jid, entry);
    }

    pub(crate) fn get(&self, jid: &str) -> Option<&PresenceEntryDto> {
        self.entries.get(jid)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &PresenceEntryDto> {
        self.entries.values()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn clear_and_shrink(&mut self) {
        self.order.clear();
        self.order.shrink_to_fit();
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    pub(crate) fn memory_bytes(&self) -> usize {
        self.entries.capacity()
            * (std::mem::size_of::<String>() + std::mem::size_of::<PresenceEntryDto>() + 8)
            + self.entries.keys().map(String::capacity).sum::<usize>()
            + self.order.capacity() * std::mem::size_of::<String>()
            + self.order.iter().map(String::capacity).sum::<usize>()
    }
}
