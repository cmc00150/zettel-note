//! Fichas que hablan de lo mismo, por peso de palabras (TF-IDF).
//! Funciona sin modelo ni conexión; cuando haya embeddings, el puerto
//! [`SemanticIndex`](crate::ports::SemanticIndex) aporta candidatos adicionales.

use crate::markup::fold;
use std::collections::HashMap;

#[derive(Default)]
pub struct TermIndex {
    terms: HashMap<String, u32>,
    names: Vec<String>,
    postings: Vec<Vec<(u32, f32)>>,
    docs: Vec<Vec<u32>>,
    live: usize,
}

impl TermIndex {
    pub fn set(&mut self, doc: u32, text: &str) {
        self.remove(doc);
        let d = doc as usize;
        if self.docs.len() <= d { self.docs.resize(d + 1, Vec::new()); }
        for (word, w) in weigh(text) {
            let t = *self.terms.entry(word).or_insert_with_key(|k| {
                self.names.push(k.clone());
                self.postings.push(Vec::new());
                self.names.len() as u32 - 1
            });
            self.postings[t as usize].push((doc, w));
            self.docs[d].push(t);
        }
        self.live += 1;
    }

    pub fn remove(&mut self, doc: u32) {
        let Some(terms) = self.docs.get_mut(doc as usize) else { return };
        let terms = std::mem::take(terms);
        if terms.is_empty() { return; }
        for t in terms { self.postings[t as usize].retain(|p| p.0 != doc); }
        self.live -= 1;
    }

    /// Los `k` documentos más parecidos, con hasta tres palabras que lo explican.
    pub fn similar(&self, text: &str, k: usize) -> Vec<(u32, f32, Vec<String>)> {
        // Una palabra que está en todas partes no distingue nada y es la más cara de recorrer.
        let too_common = (self.live / 10).max(20);
        let mut hits: HashMap<u32, (f32, Vec<(f32, u32)>)> = HashMap::new();
        for (word, w) in weigh(text) {
            let Some(&t) = self.terms.get(&word) else { continue };
            let list = &self.postings[t as usize];
            if list.is_empty() || list.len() > too_common { continue; }
            let idf = (1.0 + self.live as f32 / list.len() as f32).ln();
            for &(doc, dw) in list {
                let s = w * dw * idf * idf;
                let e = hits.entry(doc).or_default();
                e.0 += s;
                e.1.push((s, t));
            }
        }
        let mut v: Vec<_> = hits.into_iter().collect();
        v.sort_unstable_by(|a, b| b.1 .0.total_cmp(&a.1 .0).then(a.0.cmp(&b.0)));
        v.truncate(k);
        v.into_iter()
            .map(|(doc, (score, mut why))| {
                why.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
                (doc, score, why.iter().take(3).map(|w| self.names[w.1 as usize].clone()).collect())
            })
            .collect()
    }
}

fn weigh(text: &str) -> HashMap<String, f32> {
    let mut m: HashMap<String, f32> = HashMap::new();
    for word in fold(text).split(|c: char| !c.is_alphanumeric()) {
        if word.chars().count() > 3 && !STOP.contains(&word) {
            *m.entry(stem(word).to_string()).or_default() += 1.0;
        }
    }
    let norm = m.values().map(|v| v * v).sum::<f32>().sqrt().max(1.0);
    m.values_mut().for_each(|v| *v /= norm);
    m
}

/// Plurales fuera; nada más agresivo, para que las palabras sigan siendo legibles.
fn stem(w: &str) -> &str {
    if w.len() > 6 {
        if let Some(s) = w.strip_suffix("es").filter(|s| s.ends_with(['n', 'r', 'l', 'd'])) { return s; }
    }
    if w.len() > 4 && !w.ends_with("is") { w.strip_suffix('s').unwrap_or(w) } else { w }
}

const STOP: &[&str] = &[
    "para", "como", "pero", "porque", "cuando", "donde", "desde", "hasta", "entre", "sobre", "este", "esta", "esto",
    "estos", "estas", "esos", "esas", "aquel", "ellos", "ellas", "todo", "toda", "todos", "todas", "cada", "otro",
    "otra", "otros", "otras", "mismo", "misma", "muy", "mucho", "mucha", "muchos", "muchas", "menos", "algo", "nada",
    "quien", "cual", "cuya", "cuyo", "sino", "tambien", "solo", "aunque", "mientras", "siempre", "nunca", "tiene",
    "tienen", "puede", "pueden", "hace", "hacen", "sido", "estan", "seria", "haber", "habia", "hacia", "segun",
    "despues", "antes", "luego", "tanto", "tan", "mejor", "peor", "that", "this", "with", "from", "have", "they",
    "their", "there", "which", "what", "when", "where", "will", "would", "than", "then", "them", "were", "been",
    "into", "more", "most", "some", "such", "only", "also", "your", "about", "each", "other",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_explains() {
        let mut ix = TermIndex::default();
        ix.set(0, "La memoria asociativa enlaza recuerdos");
        ix.set(1, "El barco navega por el océano");
        ix.set(2, "Asociativa es la memoria de las máquinas");
        let r = ix.similar("memorias asociativas", 5);
        assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>().len(), 2);
        assert!(r[0].2.contains(&"memoria".to_string()));
        ix.remove(2);
        assert_eq!(ix.similar("memoria", 5).len(), 1);
        ix.set(0, "otra cosa distinta");
        assert!(ix.similar("memoria", 5).is_empty());
    }
}
