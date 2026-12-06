//! Conjunto de intervalos de bytes já enviados (para saber quanto do arquivo o console já recebeu,
//! mesmo com pedidos repetidos, fora de ordem ou em paralelo).

/// Intervalos semiabertos [início, fim), ordenados e sem sobreposição.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    ranges: Vec<(u64, u64)>,
}

impl Coverage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marca [start, end) como enviado.
    pub fn add(&mut self, start: u64, end: u64) {
        if start >= end {
            return;
        }
        // primeiro intervalo que termina em ou depois de `start` (pode encostar)
        let i = self.ranges.partition_point(|&(_, e)| e < start);
        let mut new = (start, end);
        let mut j = i;
        while j < self.ranges.len() && self.ranges[j].0 <= new.1 {
            new.0 = new.0.min(self.ranges[j].0);
            new.1 = new.1.max(self.ranges[j].1);
            j += 1;
        }
        self.ranges.splice(i..j, [new]);
    }

    /// Total de bytes distintos cobertos.
    pub fn total(&self) -> u64 {
        self.ranges.iter().map(|(s, e)| e - s).sum()
    }

    pub fn ranges(&self) -> &[(u64, u64)] {
        &self.ranges
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_and_counts_distinct() {
        let mut c = Coverage::new();
        c.add(0, 10);
        c.add(20, 30);
        assert_eq!(c.total(), 20);
        c.add(5, 25); // une os dois
        assert_eq!(c.ranges(), &[(0, 30)]);
        c.add(0, 30); // repetido não conta de novo
        assert_eq!(c.total(), 30);
        c.add(30, 40); // encosta
        assert_eq!(c.ranges(), &[(0, 40)]);
        c.add(100, 110);
        c.add(50, 60);
        assert_eq!(c.ranges(), &[(0, 40), (50, 60), (100, 110)]);
        c.add(45, 105);
        assert_eq!(c.ranges(), &[(0, 40), (45, 110)]);
        assert_eq!(c.total(), 105);
        c.add(7, 7); // vazio
        assert_eq!(c.total(), 105);
    }
}
