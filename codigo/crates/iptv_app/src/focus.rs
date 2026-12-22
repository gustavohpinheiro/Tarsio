// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Modelo de foco: cada tela é uma sequência horizontal de zonas, cada zona uma grade
//! `linhas × colunas`. Funções puras e determinísticas, testáveis sem UI.

/// Tempo-limite (lógico, em ms) para concluir a digitação de um número de canal.
pub const CHANNEL_ENTRY_TIMEOUT_MS: i64 = 1_500;
/// Máximo de dígitos de um número de canal.
pub const CHANNEL_ENTRY_MAX_DIGITS: usize = 4;

/// Identificação semântica de uma zona.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZoneId {
    /// Menu lateral de navegação.
    Nav,
    /// Conteúdo principal (lista/grade de canais, fontes, ajustes).
    Content,
    /// Controles do player (OSD).
    Controls,
    /// Botões do assistente de primeira execução.
    Buttons,
}

/// Zona: `len` itens dispostos em `cols` colunas (preenchimento por linhas).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Zone {
    pub id: ZoneId,
    pub len: usize,
    pub cols: usize,
}

impl Zone {
    pub fn new(id: ZoneId, len: usize, cols: usize) -> Self {
        Self {
            id,
            len,
            cols: cols.max(1),
        }
    }

    pub fn rows(&self) -> usize {
        self.len.div_ceil(self.cols)
    }
}

/// Posição do foco: zona e índice linear dentro dela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FocusPos {
    pub zone: usize,
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Resultado de um movimento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Novo foco (pode ser igual ao anterior).
    To(FocusPos),
    /// O foco bateu na borda da zona/tela nessa direção (útil para paginar).
    Edge(Dir),
}

/// Grade lógica de uma tela.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Grid {
    pub zones: Vec<Zone>,
}

impl Grid {
    pub fn new(zones: Vec<Zone>) -> Self {
        Self { zones }
    }

    /// Zona com itens mais próxima de `from` na direção `step` (±1), ignorando as vazias.
    fn neighbor_zone(&self, from: usize, step: isize) -> Option<usize> {
        let mut i = from as isize + step;
        while i >= 0 && (i as usize) < self.zones.len() {
            if self.zones[i as usize].len > 0 {
                return Some(i as usize);
            }
            i += step;
        }
        None
    }

    /// Ajusta uma posição à grade (zona/índice dentro dos limites). `None` se não há itens.
    pub fn clamp(&self, pos: FocusPos) -> Option<FocusPos> {
        if self.zones.get(pos.zone).is_some_and(|z| z.len > 0) {
            let z = self.zones[pos.zone];
            return Some(FocusPos {
                zone: pos.zone,
                index: pos.index.min(z.len - 1),
            });
        }
        let zone = self.zones.iter().position(|z| z.len > 0)?;
        Some(FocusPos { zone, index: 0 })
    }

    /// Primeira posição focável, preferindo a zona `Content`/`Controls`/`Buttons` à `Nav`.
    pub fn initial(&self) -> Option<FocusPos> {
        let zone = self
            .zones
            .iter()
            .position(|z| z.len > 0 && z.id != ZoneId::Nav)
            .or_else(|| self.zones.iter().position(|z| z.len > 0))?;
        Some(FocusPos { zone, index: 0 })
    }

    /// Calcula o novo foco. Posições inválidas são antes ajustadas por [`Grid::clamp`].
    pub fn navigate(&self, pos: FocusPos, dir: Dir) -> Option<Move> {
        let pos = self.clamp(pos)?;
        let z = self.zones[pos.zone];
        let (r, c) = (pos.index / z.cols, pos.index % z.cols);
        let to = |zone, index| Some(Move::To(FocusPos { zone, index }));
        match dir {
            Dir::Up if r > 0 => to(pos.zone, pos.index - z.cols),
            Dir::Up => Some(Move::Edge(Dir::Up)),
            Dir::Down if r + 1 < z.rows() => to(pos.zone, (pos.index + z.cols).min(z.len - 1)),
            Dir::Down => Some(Move::Edge(Dir::Down)),
            Dir::Left if c > 0 => to(pos.zone, pos.index - 1),
            Dir::Right if c + 1 < z.cols && pos.index + 1 < z.len => to(pos.zone, pos.index + 1),
            Dir::Left | Dir::Right => {
                let step = if dir == Dir::Left { -1 } else { 1 };
                let Some(nz) = self.neighbor_zone(pos.zone, step) else {
                    return Some(Move::Edge(dir));
                };
                let t = self.zones[nz];
                let tr = r.min(t.rows() - 1);
                let tc = if dir == Dir::Left { t.cols - 1 } else { 0 };
                to(nz, (tr * t.cols + tc).min(t.len - 1))
            }
        }
    }
}

/// Entrada de número de canal pelos dígitos do controle, com tempo-limite lógico.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChannelEntry {
    digits: String,
    deadline_ms: i64,
}

impl ChannelEntry {
    /// Dígitos digitados até agora (para exibir na tela).
    pub fn digits(&self) -> &str {
        &self.digits
    }

    pub fn is_empty(&self) -> bool {
        self.digits.is_empty()
    }

    /// Acrescenta um dígito e renova o prazo. Excedendo o máximo, recomeça com o novo dígito.
    pub fn push(&mut self, digit: u8, now_ms: i64) {
        if self.digits.len() >= CHANNEL_ENTRY_MAX_DIGITS {
            self.digits.clear();
        }
        self.digits.push(char::from(b'0' + digit.min(9)));
        self.deadline_ms = now_ms + CHANNEL_ENTRY_TIMEOUT_MS;
    }

    /// O prazo de digitação terminou em `now_ms`?
    pub fn expired(&self, now_ms: i64) -> bool {
        !self.digits.is_empty() && now_ms >= self.deadline_ms
    }

    /// Consome os dígitos e devolve o número (`None` se vazio).
    pub fn take_number(&mut self) -> Option<u32> {
        let n = self.digits.parse().ok();
        self.digits.clear();
        n
    }

    pub fn cancel(&mut self) {
        self.digits.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        // Nav (4 itens, 1 col) | Content (7 itens, 3 cols: 3+3+1)
        Grid::new(vec![
            Zone::new(ZoneId::Nav, 4, 1),
            Zone::new(ZoneId::Content, 7, 3),
        ])
    }

    fn at(zone: usize, index: usize) -> FocusPos {
        FocusPos { zone, index }
    }

    #[test]
    fn t_navegacao_grade_foco() {
        let g = grid();
        // dentro da grade de conteúdo
        assert_eq!(g.navigate(at(1, 0), Dir::Right), Some(Move::To(at(1, 1))));
        assert_eq!(g.navigate(at(1, 1), Dir::Down), Some(Move::To(at(1, 4))));
        // última linha é parcial: descer da col 2 (índice 5) vai para o último item (6)
        assert_eq!(g.navigate(at(1, 5), Dir::Down), Some(Move::To(at(1, 6))));
        // não há linha abaixo da última
        assert_eq!(g.navigate(at(1, 6), Dir::Down), Some(Move::Edge(Dir::Down)));
        assert_eq!(g.navigate(at(1, 1), Dir::Up), Some(Move::Edge(Dir::Up)));
        // fim da linha parcial: Right no último item = borda direita da tela
        assert_eq!(
            g.navigate(at(1, 6), Dir::Right),
            Some(Move::Edge(Dir::Right))
        );
        assert_eq!(
            g.navigate(at(1, 2), Dir::Right),
            Some(Move::Edge(Dir::Right))
        );
        // sair do conteúdo para o menu pela esquerda, mantendo a linha
        assert_eq!(g.navigate(at(1, 3), Dir::Left), Some(Move::To(at(0, 1))));
        // e voltar para o conteúdo, coluna 0, linha ajustada
        assert_eq!(g.navigate(at(0, 3), Dir::Right), Some(Move::To(at(1, 6))));
        assert_eq!(g.navigate(at(0, 0), Dir::Left), Some(Move::Edge(Dir::Left)));
        // determinismo + posição inválida é ajustada
        assert_eq!(
            g.navigate(at(1, 99), Dir::Left),
            g.navigate(at(1, 6), Dir::Left)
        );
        assert_eq!(g.initial(), Some(at(1, 0)));
    }

    #[test]
    fn zona_vazia_e_pulada() {
        let g = Grid::new(vec![
            Zone::new(ZoneId::Nav, 3, 1),
            Zone::new(ZoneId::Content, 0, 1),
            Zone::new(ZoneId::Controls, 2, 2),
        ]);
        assert_eq!(g.navigate(at(0, 1), Dir::Right), Some(Move::To(at(2, 0))));
        assert_eq!(Grid::default().navigate(at(0, 0), Dir::Up), None);
    }

    #[test]
    fn entrada_de_numero_com_tempo_limite() {
        let mut e = ChannelEntry::default();
        e.push(1, 1_000);
        e.push(2, 1_500);
        assert_eq!(e.digits(), "12");
        assert!(!e.expired(2_999));
        assert!(e.expired(3_000));
        assert_eq!(e.take_number(), Some(12));
        assert!(e.is_empty());
        assert!(!e.expired(10_000));
        for d in [1, 2, 3, 4, 5] {
            e.push(d, 0);
        }
        assert_eq!(e.digits(), "5");
    }
}
