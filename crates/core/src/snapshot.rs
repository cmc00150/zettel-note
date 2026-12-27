//! `ZGR1`: el mapa entero en un binario que la GPU casi puede leer tal cual.
//!
//! Little-endian, secciones alineadas a 4 bytes:
//! `"ZGR1" n m escala:f32` · `ids u32[n]` · `ideas i16[2n]` · `fuentes i16[2n]`
//! · `peso u8[n]` · `tipo u8[n]` · `aristas u32[2m]` (índices, no ids).
//! Una ficha ocupa 14 bytes y un enlace 8: 12.000 fichas caben en unos 400 KB.

use crate::layout::Point;

/// Tipo de una ficha sin fuente.
pub const NO_KIND: u8 = 255;

pub struct Snapshot<'a> {
    pub ids: &'a [u32],
    pub ideas: &'a [Point],
    pub sources: &'a [Point],
    pub weight: &'a [f32],
    pub kind: &'a [u8],
    pub edges: &'a [(u32, u32)],
}

impl Snapshot<'_> {
    pub fn encode(&self) -> Vec<u8> {
        let n = self.ids.len();
        assert!([self.ideas.len(), self.sources.len(), self.weight.len(), self.kind.len()] == [n; 4]);
        let reach = self.ideas.iter().chain(self.sources).flatten().fold(1.0f32, |m, v| m.max(v.abs()));
        let scale = reach / i16::MAX as f32;
        let mut b = Vec::with_capacity(16 + n * 14 + 8 + self.edges.len() * 8);
        b.extend(b"ZGR1");
        b.extend((n as u32).to_le_bytes());
        b.extend((self.edges.len() as u32).to_le_bytes());
        b.extend(scale.to_le_bytes());
        self.ids.iter().for_each(|v| b.extend(v.to_le_bytes()));
        for v in self.ideas.iter().chain(self.sources).flatten() {
            b.extend(((v / scale).round() as i16).to_le_bytes());
        }
        b.extend(self.weight.iter().map(|w| (w.clamp(0.0, 1.0) * 255.0) as u8));
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(self.kind);
        b.resize(b.len().next_multiple_of(4), 0);
        for (x, y) in self.edges { b.extend(x.to_le_bytes()); b.extend(y.to_le_bytes()); }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_are_aligned() {
        let p = [[1.0, -2.0], [3.0, 4.0], [0.0, 0.0]];
        let b = Snapshot { ids: &[7, 8, 9], ideas: &p, sources: &p, weight: &[0.0, 1.0, 0.5], kind: &[0, 1, NO_KIND], edges: &[(0, 2)] }.encode();
        assert_eq!(b.len(), 16 + 12 + 12 + 12 + 4 + 4 + 8);
        assert_eq!(&b[b.len() - 4..], &2u32.to_le_bytes());
        let y = i16::from_le_bytes([b[34], b[35]]) as f32 * f32::from_le_bytes(b[12..16].try_into().unwrap());
        assert!((y - 4.0).abs() < 1e-3);
    }
}
