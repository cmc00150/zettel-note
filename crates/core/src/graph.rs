//! Grafo de fichas en memoria. Los nodos son índices densos; el servicio
//! traduce entre índices e [`Id`](crate::Id).

use std::collections::VecDeque;

#[derive(Default, Clone)]
pub struct Graph {
    out: Vec<Vec<u32>>,
    inc: Vec<Vec<u32>>,
    edges: usize,
}

impl Graph {
    pub fn with_nodes(n: usize) -> Self {
        Self { out: vec![Vec::new(); n], inc: vec![Vec::new(); n], edges: 0 }
    }
    pub fn len(&self) -> usize { self.out.len() }
    pub fn is_empty(&self) -> bool { self.out.is_empty() }
    pub fn edge_count(&self) -> usize { self.edges }
    pub fn links(&self, n: u32) -> &[u32] { &self.out[n as usize] }
    pub fn backlinks(&self, n: u32) -> &[u32] { &self.inc[n as usize] }
    pub fn neighbours(&self, n: u32) -> impl Iterator<Item = u32> + '_ {
        self.links(n).iter().chain(self.backlinks(n)).copied()
    }
    pub fn degree(&self, n: u32) -> usize { self.links(n).len() + self.backlinks(n).len() }
    pub fn edges(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.out.iter().enumerate().flat_map(|(a, v)| v.iter().map(move |&b| (a as u32, b)))
    }

    pub fn add_node(&mut self) -> u32 {
        self.out.push(Vec::new());
        self.inc.push(Vec::new());
        self.out.len() as u32 - 1
    }

    /// Añade un enlace dirigido. Ignora bucles y repetidos.
    pub fn link(&mut self, a: u32, b: u32) -> bool {
        if a == b || self.out[a as usize].contains(&b) { return false; }
        self.out[a as usize].push(b);
        self.inc[b as usize].push(a);
        self.edges += 1;
        true
    }

    pub fn clear_links(&mut self, a: u32) {
        for b in std::mem::take(&mut self.out[a as usize]) {
            self.inc[b as usize].retain(|&x| x != a);
            self.edges -= 1;
        }
    }

    pub fn isolate(&mut self, a: u32) {
        self.clear_links(a);
        for b in std::mem::take(&mut self.inc[a as usize]) {
            self.out[b as usize].retain(|&x| x != a);
            self.edges -= 1;
        }
    }

    /// Camino más corto entre dos ideas, sin mirar la dirección de los enlaces.
    /// Busca desde los dos extremos: en redes densas visita una fracción mínima.
    pub fn path(&self, from: u32, to: u32) -> Option<Vec<u32>> {
        if from == to { return Some(vec![from]); }
        const NONE: u32 = u32::MAX;
        let mut prev = [vec![NONE; self.len()], vec![NONE; self.len()]];
        let mut queue = [VecDeque::from([from]), VecDeque::from([to])];
        prev[0][from as usize] = from;
        prev[1][to as usize] = to;
        while !queue[0].is_empty() && !queue[1].is_empty() {
            let side = (queue[1].len() < queue[0].len()) as usize;
            for _ in 0..queue[side].len() {
                let n = queue[side].pop_front().unwrap();
                for m in self.neighbours(n) {
                    if prev[side][m as usize] != NONE { continue; }
                    prev[side][m as usize] = n;
                    if prev[1 - side][m as usize] != NONE {
                        return Some(join(&prev, m));
                    }
                    queue[side].push_back(m);
                }
            }
        }
        None
    }

    /// PageRank normalizado a 0..=1: qué fichas sostienen la conversación.
    pub fn rank(&self) -> Vec<f32> {
        let n = self.len();
        if n == 0 { return Vec::new(); }
        const D: f32 = 0.85;
        let mut rank = vec![1.0 / n as f32; n];
        let mut next = vec![0.0; n];
        for _ in 0..30 {
            let dangling: f32 = (0..n).filter(|&i| self.out[i].is_empty()).map(|i| rank[i]).sum();
            next.fill((1.0 - D + D * dangling) / n as f32);
            for (a, links) in self.out.iter().enumerate() {
                let share = D * rank[a] / links.len().max(1) as f32;
                for &b in links { next[b as usize] += share; }
            }
            std::mem::swap(&mut rank, &mut next);
        }
        let max = rank.iter().copied().fold(f32::MIN_POSITIVE, f32::max);
        rank.iter_mut().for_each(|r| *r /= max);
        rank
    }
}

fn join(prev: &[Vec<u32>; 2], meet: u32) -> Vec<u32> {
    let walk = |side: usize| {
        let mut v = vec![meet];
        while prev[side][*v.last().unwrap() as usize] != *v.last().unwrap() {
            v.push(prev[side][*v.last().unwrap() as usize]);
        }
        v
    };
    let mut path = walk(0);
    path.reverse();
    path.extend(walk(1).into_iter().skip(1));
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(n: u32) -> Graph {
        let mut g = Graph::with_nodes(n as usize);
        (1..n).for_each(|i| { g.link(i, i - 1); });
        g
    }

    #[test]
    fn shortest_path_ignores_direction() {
        let mut g = chain(6);
        assert_eq!(g.path(0, 5), Some(vec![0, 1, 2, 3, 4, 5]));
        g.link(0, 4);
        assert_eq!(g.path(0, 5), Some(vec![0, 4, 5]));
        g.add_node();
        assert_eq!(g.path(0, 6), None);
        assert_eq!(g.path(3, 3), Some(vec![3]));
    }

    #[test]
    fn matches_plain_bfs_on_random_graphs() {
        let mut s = 7u32;
        let mut rnd = |n: u32| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s % n };
        for _ in 0..200 {
            let mut g = Graph::with_nodes(30);
            for _ in 0..35 { let (a, b) = (rnd(30), rnd(30)); g.link(a, b); }
            let mut dist = [usize::MAX; 30];
            let mut q = VecDeque::from([0u32]);
            dist[0] = 1;
            while let Some(n) = q.pop_front() {
                for m in g.neighbours(n) {
                    if dist[m as usize] == usize::MAX { dist[m as usize] = dist[n as usize] + 1; q.push_back(m); }
                }
            }
            for t in 0..30 {
                let p = g.path(0, t);
                assert_eq!(p.as_ref().map_or(usize::MAX, Vec::len), dist[t as usize]);
                if let Some(p) = p { assert!(p.windows(2).all(|w| g.neighbours(w[0]).any(|x| x == w[1]))); }
            }
        }
    }

    #[test]
    fn isolating_keeps_counts() {
        let mut g = chain(4);
        g.isolate(1);
        assert_eq!((g.edge_count(), g.degree(0), g.degree(2)), (1, 0, 1));
    }

    #[test]
    fn hubs_rank_first() {
        let mut g = Graph::with_nodes(5);
        (1..5).for_each(|i| { g.link(i, 0); });
        let r = g.rank();
        assert_eq!(r[0], 1.0);
        assert!(r[1] < 0.5);
    }
}
