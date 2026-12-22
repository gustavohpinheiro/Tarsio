// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Manutenção do arquivo do banco depois de importações grandes: o SQLite não devolve ao sistema
//! as páginas liberadas pela troca de geração do catálogo, e o WAL cresce até o checkpoint.
//! Em aparelhos com pouco armazenamento isso importa mais do que a velocidade.

use crate::error::Result;
use crate::Store;

/// Fração mínima de páginas livres para valer um `VACUUM` (reescreve o arquivo inteiro).
const VACUUM_FREE_RATIO: f64 = 0.20;

impl Store {
    fn pragma_i64(&self, name: &str) -> Result<i64> {
        Ok(self
            .conn
            .query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))?)
    }

    /// Tamanho lógico do banco em bytes (páginas x tamanho da página).
    pub fn db_bytes(&self) -> Result<u64> {
        Ok((self.pragma_i64("page_count")? * self.pragma_i64("page_size")?) as u64)
    }

    /// Bytes ocupados por páginas livres (recuperáveis com [`Store::compact`]).
    pub fn free_bytes(&self) -> Result<u64> {
        Ok((self.pragma_i64("freelist_count")? * self.pragma_i64("page_size")?) as u64)
    }

    /// Depois de uma importação grande: esvazia o WAL (o arquivo `-wal` volta a zero), atualiza as
    /// estatísticas do planejador (`PRAGMA optimize`) e, se mais de 20% do arquivo é espaço livre,
    /// compacta com `VACUUM`. Tudo é melhor-esforço: a falta de espaço em disco para o `VACUUM`
    /// não é erro (o banco continua íntegro, só maior).
    pub fn optimize_after_import(&mut self) -> Result<()> {
        // `optimize` grava estatísticas: faz-se antes do VACUUM e do checkpoint final
        self.conn.execute_batch("PRAGMA optimize")?;
        let total = self.pragma_i64("page_count")?.max(1) as f64;
        let free = self.pragma_i64("freelist_count")? as f64;
        if free / total >= VACUUM_FREE_RATIO {
            let _ = self.compact();
        }
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .ok();
        Ok(())
    }

    /// Reescreve o arquivo sem páginas livres e esvazia o WAL.
    pub fn compact(&mut self) -> Result<()> {
        self.conn.execute_batch("VACUUM")?;
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .ok();
        Ok(())
    }

    /// Resumo para diagnóstico (usado pela medição do catálogo): bytes de texto por coluna.
    pub fn debug_sizes(&self) -> Result<String> {
        let mut out = format!(
            "page_size {} | páginas {} | livres {} | lógico {:.1} MB\n",
            self.pragma_i64("page_size")?,
            self.pragma_i64("page_count")?,
            self.pragma_i64("freelist_count")?,
            self.db_bytes()? as f64 / 1048576.0
        );
        let cols: &[(&str, &[&str])] = &[
            (
                "channels",
                &[
                    "source_id",
                    "id",
                    "name",
                    "logo",
                    "grp",
                    "category_id",
                    "tvg_id",
                    "tvg_name",
                    "url",
                ],
            ),
            (
                "vod",
                &["source_id", "id", "title", "cover", "category_id", "url"],
            ),
            (
                "series",
                &["source_id", "id", "title", "cover", "category_id"],
            ),
            (
                "episodes",
                &["source_id", "id", "series_id", "title", "url"],
            ),
        ];
        for (t, cs) in cols {
            let n: i64 = self
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))?;
            out.push_str(&format!("{t} ({n} linhas), bytes de texto:"));
            for c in *cs {
                let b: i64 = self.conn.query_row(
                    &format!("SELECT COALESCE(SUM(LENGTH(CAST({c} AS BLOB))), 0) FROM {t}"),
                    [],
                    |r| r.get(0),
                )?;
                out.push_str(&format!(" {c}={:.1}MB", b as f64 / 1048576.0));
            }
            out.push('\n');
        }
        // bytes por tabela/índice (só se o SQLite foi compilado com a tabela virtual `dbstat`)
        if let Ok(mut st) = self
            .conn
            .prepare("SELECT name, SUM(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC LIMIT 16")
        {
            if let Ok(rows) =
                st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            {
                out.push_str("maiores objetos:");
                for (n, b) in rows.flatten() {
                    out.push_str(&format!(" {n}={:.1}MB", b as f64 / 1048576.0));
                }
                out.push('\n');
            }
        }
        Ok(out)
    }
}
