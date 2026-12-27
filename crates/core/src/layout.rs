//! Disposición del mapa por fuerzas, con Barnes-Hut (O(n log n)) y en paralelo.
//!
//! Parte ya desplegado: cada ficha nace al lado de la que continúa, en ramas. Después
//! solo se atraen las enlazadas, y tiran más cuanto más estiradas; todas se apartan de
//! las cercanas; un tirón suave hacia el centro las mantiene en un disco; y ninguna
//! tarjeta pisa a otra, porque se separan según su tamaño real.
//!
//! Acepta posiciones previas: al añadir una ficha el mapa se acomoda, no salta.

use crate::graph::Graph;

pub type Point = [f32; 2];

const LEAF: usize = 8;
const THETA2: f32 = 0.81;
/// Distancia a la que descansa un enlace: pegadas, sin taparse.
const LINK: f32 = 1.8;
/// Alcance final de la repulsión.
const REACH: f32 = 3.0;
/// Alcance al empezar: lo justo para que las ramas se hagan sitio.
const WIDE: f32 = 20.0;
/// Hueco entre tarjetas: deja sitio para que la elegida crezca sin tapar a nadie.
const GAP: f32 = 0.2;

/// Lado de una tarjeta según su peso (0 a 1). El mismo que dibuja `map.js`.
fn side(weight: f32) -> f32 { 1.2 * (0.55 + 1.15 * weight.clamp(0.0, 1.0).sqrt()) }

struct Cell { centre: Point, mass: f32, size2: f32, kids: [u32; 4], start: u32, end: u32 }

struct Tree { cells: Vec<Cell>, order: Vec<u32> }

impl Tree {
    fn build(pos: &[Point]) -> Self {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in pos {
            for k in 0..2 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
        }
        let size = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1e-3);
        let mut t = Tree { cells: Vec::with_capacity(pos.len()), order: (0..pos.len() as u32).collect() };
        t.split(pos, 0, pos.len(), lo, size, 0);
        t
    }

    fn split(&mut self, pos: &[Point], start: usize, end: usize, lo: Point, size: f32, depth: u8) -> u32 {
        let slice = &self.order[start..end];
        let mass = slice.len() as f32;
        let sum = slice.iter().fold([0.0; 2], |s, &i| [s[0] + pos[i as usize][0], s[1] + pos[i as usize][1]]);
        let id = self.cells.len() as u32;
        self.cells.push(Cell {
            centre: [sum[0] / mass, sum[1] / mass], mass, size2: size * size,
            kids: [0; 4], start: start as u32, end: end as u32,
        });
        if slice.len() <= LEAF || depth > 24 { return id; }
        let half = size / 2.0;
        let mid = [lo[0] + half, lo[1] + half];
        let quad = |i: &u32| {
            let p = pos[*i as usize];
            (p[0] >= mid[0]) as usize | ((p[1] >= mid[1]) as usize) << 1
        };
        self.order[start..end].sort_unstable_by_key(quad);
        let mut from = start;
        for q in 0..4 {
            let to = from + self.order[from..end].partition_point(|i| quad(i) <= q);
            if to > from {
                let lo = [lo[0] + half * (q & 1) as f32, lo[1] + half * (q >> 1) as f32];
                self.cells[id as usize].kids[q] = self.split(pos, from, to, lo, half, depth + 1);
            }
            from = to;
        }
        id
    }

    fn repulsion(&self, pos: &[Point], i: usize, reach: f32, stack: &mut Vec<u32>) -> Point {
        let p = pos[i];
        let mut f = [0.0; 2];
        let mut push = |q: Point, mass: f32| {
            let d = [p[0] - q[0], p[1] - q[1]];
            let q = d[0] * d[0] + d[1] * d[1];
            let k = mass / (q + 0.05) / (1.0 + q / (reach * reach));
            f[0] += d[0] * k;
            f[1] += d[1] * k;
        };
        stack.clear();
        stack.push(0);
        while let Some(c) = stack.pop() {
            let c = &self.cells[c as usize];
            let d = [p[0] - c.centre[0], p[1] - c.centre[1]];
            if c.size2 < THETA2 * (d[0] * d[0] + d[1] * d[1]) {
                push(c.centre, c.mass);
            } else if c.kids == [0; 4] {
                for &j in &self.order[c.start as usize..c.end as usize] {
                    if j as usize != i { push(pos[j as usize], 1.0); }
                }
            } else {
                stack.extend(c.kids.iter().filter(|&&k| k != 0));
            }
        }
        f
    }
}

/// Espiral de Vogel: reparte puntos sin solaparlos. Punto de partida y rejilla de grupos.
pub fn spiral(i: usize, spacing: f32) -> Point {
    let (r, a) = (spacing * (i as f32 + 0.5).sqrt(), i as f32 * 2.399_963);
    [r * a.cos(), r * a.sin()]
}

/// Punto de partida: cada grupo de fichas enlazadas se abre en ramas desde su centro,
/// con más ángulo para la rama que más fichas lleva. Así ninguna nace lejos de la suya.
fn bloom(g: &Graph) -> Vec<Point> {
    struct Walk { up: Vec<u32>, size: Vec<u32>, depth: Vec<u32> }
    impl Walk {
        /// Recorrido a lo ancho, con cuántas fichas cuelgan de cada una.
        fn from(&mut self, g: &Graph, root: u32, seen: &mut [bool]) -> Vec<u32> {
            let mut q = vec![root];
            seen[root as usize] = true;
            (self.up[root as usize], self.depth[root as usize]) = (NONE, 0);
            let mut h = 0;
            while let Some(&i) = q.get(h) {
                for j in g.neighbours(i) {
                    if std::mem::replace(&mut seen[j as usize], true) { continue; }
                    self.up[j as usize] = i;
                    self.depth[j as usize] = self.depth[i as usize] + 1;
                    q.push(j);
                }
                h += 1;
            }
            for &i in &q { self.size[i as usize] = 1; }
            for &i in q[1..].iter().rev() { self.size[self.up[i as usize] as usize] += self.size[i as usize]; }
            q
        }
    }
    const NONE: u32 = u32::MAX;
    let n = g.len();
    let mut w = Walk { up: vec![NONE; n], size: vec![0; n], depth: vec![0; n] };
    let mut seen = vec![false; n];
    let mut parts = Vec::new();
    for i in 0..n as u32 {
        if seen[i as usize] { continue; }
        let count = w.from(g, i, &mut seen).len();
        // El centro: ninguna de sus ramas lleva más de la mitad.
        let mut c = i;
        while let Some(j) = g.neighbours(c).find(|&j| w.up[j as usize] == c && w.size[j as usize] as usize * 2 > count) { c = j; }
        parts.push((c, count));
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.1));

    seen.fill(false);
    let mut pos = vec![[0.0; 2]; n];
    let mut wedge = vec![(0.0f32, 0.0f32); n];
    let mut used = 0usize;
    for (root, count) in parts {
        let q = w.from(g, root, &mut seen);
        let mut ring = vec![0.0f32];
        for (k, &i) in q.iter().enumerate() {
            let d = w.depth[i as usize] as usize;
            if d == ring.len() { ring.push(0.0); }
            if d > 0 { ring[d] = 1.125 * (k as f32 + 1.0).sqrt(); }
        }
        // Un hilo largo se enrolla en vez de salirse del disco.
        let mut twist = vec![0.0f32];
        for d in 1..ring.len() {
            twist.push(twist[d - 1] + (2.2 - (ring[d] - ring[d - 1]).powi(2)).max(0.0).sqrt() / ring[d]);
        }
        let r = if used > 0 { 1.125 * (used as f32).sqrt() + 0.9 * (count as f32).sqrt() } else { 0.0 };
        let turn = (used as f32 * 2.399_963) % std::f32::consts::TAU;
        let centre = [r * turn.cos(), r * turn.sin()];
        used += count;
        wedge[root as usize] = (0.0, std::f32::consts::TAU);
        for &i in &q {
            let (from, to) = wedge[i as usize];
            let k = w.depth[i as usize] as usize;
            let (a, d) = ((from + to) / 2.0 + twist[k], ring[k]);
            pos[i as usize] = [centre[0] + d * a.cos(), centre[1] + d * a.sin()];
            // El ángulo de cada ficha se reparte entre sus ramas, según cuántas lleva cada una.
            let share = (to - from) / (w.size[i as usize] - 1).max(1) as f32;
            let mut a = from;
            for j in g.neighbours(i) {
                if w.up[j as usize] != i || wedge[j as usize].1 != 0.0 { continue; }
                let b = a + share * w.size[j as usize] as f32;
                wedge[j as usize] = (a, b);
                a = b;
            }
        }
    }
    pos
}

/// Separa las tarjetas que se pisan, por el lado que menos haya que moverlas. La grande se mueve menos.
fn apart(pos: &mut [Point], side: &[f32], rounds: usize) {
    const CELL: f32 = 2.4;
    const NONE: u32 = u32::MAX;
    let cell = |p: Point| ((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32);
    let mut head: std::collections::HashMap<(i32, i32), u32> = Default::default();
    let mut next = vec![NONE; pos.len()];
    for r in 0..rounds {
        // Si no caben con todo el hueco, se va cediendo hueco, nunca tarjeta.
        let gap = GAP * (1.5 * (1.0 - r as f32 / rounds as f32)).min(1.0) + 0.02;
        let mut hits = 0;
        head.clear();
        for (i, p) in pos.iter().enumerate() { next[i] = head.insert(cell(*p), i as u32).unwrap_or(NONE); }
        for i in 0..pos.len() {
            let (x, y) = cell(pos[i]);
            for c in 0..9 {
                let mut at = head.get(&(x + c % 3 - 1, y + c / 3 - 1)).copied().unwrap_or(NONE);
                while at != NONE {
                    let j = at as usize;
                    at = next[j];
                    if j <= i { continue; }
                    let both = side[i] + side[j];
                    let d = [pos[j][0] - pos[i][0], pos[j][1] - pos[i][1]];
                    let over = [0.47 * both + gap - d[0].abs(), 0.32 * both + gap - d[1].abs()];
                    if over[0] <= 0.01 || over[1] <= 0.01 { continue; }
                    let k = (over[0] >= over[1]) as usize;
                    let s = if d[k] < 0.0 { -over[k] } else { over[k] };
                    pos[i][k] -= s * side[j] / both;
                    pos[j][k] += s * side[i] / both;
                    hits += 1;
                }
            }
        }
        if hits == 0 { break; }
    }
}

/// `weight` (0 a 1) da el tamaño de cada ficha. `warm` son posiciones anteriores; las que no tienen nacen junto a una vecina.
pub fn force(g: &Graph, weight: &[f32], warm: &[Option<Point>], iterations: usize) -> Vec<Point> {
    let n = g.len();
    if n == 0 { return Vec::new(); }
    let known = |i: usize| warm.get(i).copied().flatten();
    let is_warm = (0..n).any(|i| known(i).is_some());
    let mut pos: Vec<Point> = if !is_warm { bloom(g) } else {
        (0..n).map(|i| {
            let jitter = spiral(i, 0.02);
            known(i)
                .or_else(|| {
                    let p = g.neighbours(i as u32).find_map(|m| known(m as usize))?;
                    Some([p[0] + jitter[0] % 1.0 + 0.3, p[1] + jitter[1] % 1.0])
                })
                .unwrap_or_else(|| spiral(i, 1.4))
        }).collect()
    };
    let side: Vec<f32> = (0..n).map(|i| side(weight.get(i).copied().unwrap_or(0.0))).collect();
    if n < 2 { return pos; }

    let gravity = 0.1 / (n as f32).powf(0.25);
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get()).min(n / 512 + 1);
    let chunk = n.div_ceil(threads);
    let mut force = vec![[0.0f32; 2]; n];

    for round in 0..iterations {
        let u = round as f32 / iterations as f32;
        let heat = if is_warm { 0.4 * (1.0 - u) + 0.02 } else { (2.0 * (1.0 - u)).max(0.03) };
        let reach = if is_warm { REACH } else { WIDE * (REACH / WIDE).powf((u * 1.6).min(1.0)) };
        let tree = Tree::build(&pos);
        std::thread::scope(|s| {
            for (c, out) in force.chunks_mut(chunk).enumerate() {
                let (tree, pos) = (&tree, &pos);
                s.spawn(move || {
                    let mut stack = Vec::with_capacity(128);
                    for (k, f) in out.iter_mut().enumerate() {
                        let i = c * chunk + k;
                        let r = tree.repulsion(pos, i, reach, &mut stack);
                        let p = pos[i];
                        let mut a = [-p[0] * gravity, -p[1] * gravity];
                        let pull = 0.9 / (1.0 + g.degree(i as u32) as f32 * 0.05);
                        for m in g.neighbours(i as u32) {
                            let q = pos[m as usize];
                            let d = [q[0] - p[0], q[1] - p[1]];
                            let len = (d[0] * d[0] + d[1] * d[1]).sqrt().max(0.1);
                            let k = pull * (1.0 - LINK / len) * (1.0 + 0.5 * (len / LINK - 1.0).max(0.0));
                            a[0] += d[0] * k;
                            a[1] += d[1] * k;
                        }
                        *f = [r[0] * 0.9 + a[0], r[1] * 0.9 + a[1]];
                    }
                });
            }
        });
        for (i, (p, f)) in pos.iter_mut().zip(&force).enumerate() {
            let len = (f[0] * f[0] + f[1] * f[1]).sqrt();
            // Con muchos muelles se reparte el paso, para que no vibre.
            let k = if len > heat { heat / len } else { 1.0 } * 0.8 / (1.0 + g.degree(i as u32) as f32 * 0.12);
            p[0] += f[0] * k;
            p[1] += f[1] * k;
        }
        if u > 0.7 && round % 5 == 0 { apart(&mut pos, &side, 1); }
    }
    apart(&mut pos, &side, 200);
    pos
}

/// Cada grupo en su propia espiral y los grupos, de mayor a menor, en anillos
/// sin solaparse. Es la vista «por fuente».
pub fn grouped(group: &[u32], weight: &[f32]) -> Vec<Point> {
    let mut members: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    for (i, &g) in group.iter().enumerate() { members.entry(g).or_default().push(i); }
    let mut groups: Vec<_> = members.into_values().collect();
    groups.sort_by_key(|m| std::cmp::Reverse(m.len()));

    let mut placed: Vec<(Point, f32)> = Vec::with_capacity(groups.len());
    let mut pos = vec![[0.0; 2]; group.len()];
    let mut from = 0;
    let mut last = 0;
    for m in groups {
        let r = (m.len() as f32).sqrt() * 0.95 + 1.2;
        // Los grupos llegan ordenados por tamaño: se retoma la búsqueda donde acabó la anterior.
        if m.len() != last { from = from / 2; last = m.len(); }
        let centre = loop {
            let c = spiral(from, 1.1);
            from += 1;
            if placed.iter().all(|(p, q)| (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) > (q + r).powi(2)) { break c; }
        };
        placed.push((centre, r));
        for (k, i) in m.into_iter().enumerate() {
            let s = spiral(k, 0.95);
            pos[i] = [centre[0] + s[0], centre[1] + s[1]];
        }
    }
    apart(&mut pos, &weight.iter().map(|&w| side(w)).collect::<Vec<_>>(), 200);
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_cliques() -> Graph {
        let mut g = Graph::with_nodes(20);
        for c in [0u32, 10] { for a in 0..10 { for b in 0..a { g.link(c + a, c + b); } } }
        g.link(0, 10);
        g
    }
    fn dist(a: Point, b: Point) -> f32 { ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() }

    #[test]
    fn linked_ideas_end_up_together() {
        let p = force(&two_cliques(), &[], &[], 300);
        assert!(p.iter().flatten().all(|v| v.is_finite()));
        let near = dist(p[3], p[7]);
        let far = dist(p[3], p[17]);
        assert!(far > near * 1.5, "cerca {near}, lejos {far}");
    }

    #[test]
    fn links_stay_short_in_a_large_map() {
        // Hilos: cada ficha continúa una de las últimas.
        let mut g = Graph::with_nodes(1500);
        for i in 1..1500u32 { g.link(i, i - 1 - (i * 7919) % i.min(5)); }
        let weight = g.rank();
        let p = force(&g, &weight, &[], 300);
        let mut len: Vec<f32> = g.edges().map(|(a, b)| dist(p[a as usize], p[b as usize])).collect();
        len.sort_by(f32::total_cmp);
        assert!(len[len.len() / 2] < LINK * 2.0, "mediana {}", len[len.len() / 2]);
        assert!(len[len.len() / 50] > 0.8, "tapadas {}", len[len.len() / 50]);
        assert!(len[len.len() - 1] < LINK * 8.0, "la más larga {}", len[len.len() - 1]);
        // Ninguna tarjeta pisa a otra, con el tamaño con que se dibujan.
        for i in 0..1500 { for j in 0..i {
            let both = side(weight[i]) + side(weight[j]);
            assert!((p[i][0] - p[j][0]).abs() >= 0.47 * both || (p[i][1] - p[j][1]).abs() >= 0.32 * both, "{i} pisa a {j}");
        } }
        // En disco: nada se queda muy lejos del centro.
        let far = p.iter().map(|q| dist(*q, [0.0; 2])).fold(0.0, f32::max);
        assert!(far < 3.0 * (1500f32).sqrt(), "radio {far}");
    }

    #[test]
    fn coincident_points_do_not_blow_up() {
        let g = Graph::with_nodes(500);
        let p = force(&g, &[], &vec![Some([1.0, 1.0]); 500], 5);
        assert!(p.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn warm_start_barely_moves_the_map() {
        let g = two_cliques();
        let a = force(&g, &[], &[], 400);
        let b = force(&g, &[], &a.iter().copied().map(Some).collect::<Vec<_>>(), 30);
        let size = dist(a[3], a[17]);
        assert!(a.iter().zip(&b).all(|(&a, &b)| dist(a, b) < size * 0.5));
    }

    #[test]
    fn groups_do_not_overlap() {
        let group: Vec<u32> = (0..300).map(|i| i % 7).collect();
        let p = grouped(&group, &[0.0; 300]);
        for i in 0..300 { for j in 0..i { assert!(dist(p[i], p[j]) > 0.4); } }
    }
}
