//! Búsqueda por significado: vectores comprimidos a un byte por dimensión y
//! comparación directa. Con 100.000 fichas son pocos milisegundos, así que no
//! hace falta un índice aproximado que mantener.

use crate::Id;
use std::collections::HashMap;

#[derive(Default, Clone)]
pub struct Vectors { dims: usize, data: Vec<i8>, ids: Vec<Id>, at: HashMap<Id, usize> }

/// Normaliza y comprime. El coseno resultante se desvía menos de una centésima.
pub fn quantize(v: &[f32]) -> Vec<i8> {
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    // La mayor componente ocupa todo el rango: con 1/√dims por componente, 127 fijo desperdiciaría bits.
    let top = v.iter().fold(1e-9f32, |m, x| m.max(x.abs())) / len;
    v.iter().map(|x| (x / len / top * 127.0).round() as i8).collect()
}

fn dot(a: &[i8], b: &[i8]) -> i32 {
    a.chunks(256).zip(b.chunks(256)).map(|(a, b)| a.iter().zip(b).map(|(&x, &y)| x as i32 * y as i32).sum::<i32>()).sum()
}

impl Vectors {
    pub fn len(&self) -> usize { self.ids.len() }
    pub fn is_empty(&self) -> bool { self.ids.is_empty() }

    pub fn set(&mut self, id: Id, v: &[i8]) {
        if self.dims != v.len() { *self = Vectors { dims: v.len(), ..Default::default() }; }
        if let Some(&i) = self.at.get(&id) {
            self.data[i * self.dims..(i + 1) * self.dims].copy_from_slice(v);
        } else {
            self.at.insert(id, self.ids.len());
            self.ids.push(id);
            self.data.extend_from_slice(v);
        }
    }

    pub fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        let old = std::mem::take(self);
        for (i, &id) in old.ids.iter().enumerate() {
            if keep(id) { self.set(id, &old.data[i * old.dims..(i + 1) * old.dims]); }
        }
    }

    fn row(&self, i: usize) -> &[i8] { &self.data[i * self.dims..(i + 1) * self.dims] }
    fn norms(&self) -> Vec<f32> { (0..self.len()).map(|i| (dot(self.row(i), self.row(i)) as f32).sqrt().max(1.0)).collect() }

    /// Las más cercanas. Solo devuelve las que destacan sobre el parecido medio con
    /// todo el fichero: la escala del coseno cambia mucho de un modelo a otro.
    pub fn nearest(&self, q: &[i8], k: usize) -> Vec<(Id, f32)> {
        if q.len() != self.dims || self.is_empty() { return vec![]; }
        let qn = (dot(q, q) as f32).sqrt().max(1.0);
        let mut v: Vec<(Id, f32)> = self.norms().iter().enumerate().map(|(i, n)| (self.ids[i], dot(q, self.row(i)) as f32 / (n * qn))).collect();
        let mean = v.iter().map(|x| x.1).sum::<f32>() / v.len() as f32;
        let dev = (v.iter().map(|x| (x.1 - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
        if v.len() >= 12 { v.retain(|x| x.1 > mean + 1.2 * dev); }
        v.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(k);
        v
    }

    /// Las `k` parejas más parecidas de cada ficha, cada una una sola vez.
    pub fn pairs(&self, k: usize) -> Vec<(Id, Id, f32)> {
        let n = self.len();
        if n < 2 { return vec![]; }
        let norms = self.norms();
        let threads = std::thread::available_parallelism().map_or(1, |t| t.get()).min(n);
        let mut best: Vec<Vec<(f32, u32)>> = vec![vec![]; n];
        let chunk = n.div_ceil(threads);
        std::thread::scope(|s| {
            for (c, out) in best.chunks_mut(chunk).enumerate() {
                let norms = &norms;
                s.spawn(move || for (j, top) in out.iter_mut().enumerate() {
                    let i = c * chunk + j;
                    for o in 0..n {
                        if o == i { continue; }
                        let s = dot(self.row(i), self.row(o)) as f32 / (norms[i] * norms[o]);
                        if top.len() < k || s > top[top.len() - 1].0 {
                            let at = top.partition_point(|x| x.0 >= s);
                            top.insert(at, (s, o as u32));
                            top.truncate(k);
                        }
                    }
                });
            }
        });
        let mut out = Vec::new();
        for (i, top) in best.iter().enumerate() {
            for &(s, o) in top {
                let mutual = best[o as usize].iter().any(|x| x.1 as usize == i);
                if !mutual || i < o as usize { out.push((self.ids[i], self.ids[o as usize], s)); }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_meanings_come_first() {
        let mut v = Vectors::default();
        let dir = |a: f32| { let mut x = vec![0.01f32; 64]; x[0] = a.cos(); x[1] = a.sin(); quantize(&x) };
        for i in 0..40 { v.set(i + 1, &dir(i as f32 * 0.15)); }
        let r = v.nearest(&dir(0.31), 3);
        assert_eq!(r[0].0, 3);
        assert!(r[0].1 > 0.99 && r[0].1 <= 1.001);
        assert!(v.pairs(2).iter().all(|&(a, b, _)| a.abs_diff(b) <= 2 || a.abs_diff(b) >= 38));
        v.set(3, &dir(3.0));
        assert_ne!(v.nearest(&dir(0.31), 1)[0].0, 3);
        v.retain(|id| id < 10);
        assert_eq!(v.len(), 9);
        assert!(v.nearest(&[1, 2], 3).is_empty()); // otro modelo, otras dimensiones
    }
}
