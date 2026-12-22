// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Migrações sequenciais controladas por `PRAGMA user_version`.
//!
//! Cada entrada de [`MIGRATIONS`] leva o esquema da versão `i` para `i + 1`. Nunca edite uma
//! migração já publicada: acrescente uma nova ao final.

use rusqlite::Connection;

use crate::error::StoreError;

/// Migração 1: fontes e catálogo versionado por `generation`.
const V1_CATALOGO: &str = "
CREATE TABLE sources (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    kind          TEXT NOT NULL,
    url           TEXT NOT NULL,
    username      TEXT,
    secret_ref    TEXT,           -- chave no cofre; a senha NUNCA é gravada aqui
    user_agent    TEXT,
    refresh_hours INTEGER,
    generation    INTEGER NOT NULL DEFAULT 0,
    last_refresh  INTEGER         -- instante Unix (UTC) da última atualização
);

CREATE TABLE categories (
    source_id  TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    id         TEXT NOT NULL,
    name       TEXT NOT NULL,
    renamed    TEXT,              -- nome escolhido pelo usuário (prevalece sobre `name`)
    sort_order INTEGER NOT NULL DEFAULT 0,
    hidden     INTEGER NOT NULL DEFAULT 0,
    locked     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source_id, kind, id)
) WITHOUT ROWID;

CREATE TABLE channels (
    source_id   TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation  INTEGER NOT NULL,
    id          TEXT NOT NULL,
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL,
    number      INTEGER,
    logo        TEXT,
    grp         TEXT,
    category_id TEXT,
    tvg_id      TEXT,
    tvg_name    TEXT,
    tvg_shift   REAL,
    url         TEXT NOT NULL,
    catchup     TEXT,
    user_agent  TEXT,
    referrer    TEXT,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_channels_cat ON channels (source_id, generation, category_id, position);
CREATE INDEX idx_channels_tvg ON channels (source_id, generation, tvg_id);

CREATE TABLE vod (
    source_id    TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation   INTEGER NOT NULL,
    id           TEXT NOT NULL,
    position     INTEGER NOT NULL,
    title        TEXT NOT NULL,
    cover        TEXT,
    plot         TEXT,
    year         INTEGER,
    rating       REAL,
    duration_secs INTEGER,
    container    TEXT,
    category_id  TEXT,
    url          TEXT NOT NULL,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_vod_cat ON vod (source_id, generation, category_id, position);

CREATE TABLE series (
    source_id   TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation  INTEGER NOT NULL,
    id          TEXT NOT NULL,
    position    INTEGER NOT NULL,
    title       TEXT NOT NULL,
    cover       TEXT,
    plot        TEXT,
    rating      REAL,
    category_id TEXT,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_series_cat ON series (source_id, generation, category_id, position);

CREATE TABLE episodes (
    source_id     TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation    INTEGER NOT NULL,
    id            TEXT NOT NULL,
    series_id     TEXT NOT NULL,
    season        INTEGER NOT NULL,
    number        INTEGER NOT NULL,
    title         TEXT NOT NULL,
    duration_secs INTEGER,
    container     TEXT,
    url           TEXT NOT NULL,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
CREATE INDEX idx_episodes_series ON episodes (source_id, generation, series_id, season, number);
";

/// Migração 2: EPG, perfis, favoritos, progresso, controle parental e configurações.
const V2_USUARIO_E_EPG: &str = "
CREATE TABLE epg_channels (
    id            TEXT PRIMARY KEY,
    display_names TEXT NOT NULL,  -- JSON: lista de nomes
    icon          TEXT
);

CREATE TABLE programmes (         -- instantes Unix em UTC (invariante I1)
    channel_id TEXT NOT NULL,
    start      INTEGER NOT NULL,
    stop       INTEGER NOT NULL,
    title      TEXT NOT NULL,
    desc       TEXT,
    category   TEXT,
    PRIMARY KEY (channel_id, start)
) WITHOUT ROWID;
CREATE INDEX idx_programmes_stop ON programmes (channel_id, stop);

CREATE TABLE profiles (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);
INSERT INTO profiles (id, name, created_at) VALUES (1, 'Padrão', 0);

-- Favoritos por perfil, pela chave natural do item (não pelo rowid): sobrevivem às trocas de geração.
CREATE TABLE favorites (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id  TEXT NOT NULL,
    kind       TEXT NOT NULL,
    item_key   TEXT NOT NULL,
    alt_key    TEXT,              -- chave alternativa (ex.: tvg-id) para re-vincular
    added_at   INTEGER NOT NULL,
    PRIMARY KEY (profile_id, source_id, kind, item_key)
) WITHOUT ROWID;

CREATE TABLE progress (
    profile_id    INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id     TEXT NOT NULL,
    kind          TEXT NOT NULL,
    item_key      TEXT NOT NULL,
    position_secs INTEGER NOT NULL,
    duration_secs INTEGER,
    updated_at    INTEGER NOT NULL,
    PRIMARY KEY (profile_id, source_id, kind, item_key)
) WITHOUT ROWID;

CREATE TABLE parental (           -- no máximo uma linha
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    salt       BLOB NOT NULL,
    hash       BLOB NOT NULL,
    iterations INTEGER NOT NULL
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
";

/// Migração 3: notas do IMDb (resultado do trabalho em fluxo; o catálogo guarda só a chave).
/// `rkey` = chave `título|ano` do item (preenchida na importação e, para linhas antigas,
/// na abertura do banco); `imdb_seen` guarda as chaves já processadas (para saber o que é novo).
const V3_NOTAS_IMDB: &str = "
ALTER TABLE vod ADD COLUMN rkey TEXT;
ALTER TABLE series ADD COLUMN rkey TEXT;
CREATE TABLE imdb_ratings (
    kind       TEXT NOT NULL,        -- 'm' filme, 's' série
    k          TEXT NOT NULL,        -- chave `título|ano`
    imdb_id    TEXT NOT NULL,
    rating10   INTEGER NOT NULL,     -- nota x10 (7.8 -> 78)
    votes      INTEGER NOT NULL,
    confidence INTEGER NOT NULL,
    matched_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, k)
) WITHOUT ROWID;
CREATE TABLE imdb_seen (
    kind TEXT NOT NULL,
    k    TEXT NOT NULL,
    at   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, k)
) WITHOUT ROWID;
";

/// Migração 4: catálogo compacto (ver `prefix.rs`). URLs de stream e de imagem viram
/// (id do prefixo, sufixo); `grp` e `tvg_name` iguais a `category_id`/`name` viram `''`
/// (a leitura devolve o valor original); o índice por `tvg_id` só cobre quem tem `tvg_id`.
/// A conversão das linhas já gravadas é feita por [`compact_legacy_rows`] na mesma transação.
const V4_CATALOGO_COMPACTO: &str = "
CREATE TABLE url_prefixes (
    source_id  TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    generation INTEGER NOT NULL,
    id         INTEGER NOT NULL,
    prefix     TEXT NOT NULL,
    PRIMARY KEY (source_id, generation, id)
) WITHOUT ROWID;
ALTER TABLE channels ADD COLUMN url_pfx INTEGER NOT NULL DEFAULT 0;
ALTER TABLE channels ADD COLUMN logo_pfx INTEGER NOT NULL DEFAULT 0;
ALTER TABLE vod ADD COLUMN url_pfx INTEGER NOT NULL DEFAULT 0;
ALTER TABLE vod ADD COLUMN cover_pfx INTEGER NOT NULL DEFAULT 0;
ALTER TABLE series ADD COLUMN cover_pfx INTEGER NOT NULL DEFAULT 0;
ALTER TABLE episodes ADD COLUMN url_pfx INTEGER NOT NULL DEFAULT 0;
DROP INDEX idx_channels_tvg;
CREATE INDEX idx_channels_tvg ON channels (source_id, generation, tvg_id) WHERE tvg_id IS NOT NULL;
";

/// Migração 5: `imdb_seen` passa a guardar só o cache negativo (as chaves com nota já estão em
/// `imdb_ratings`).
const V5_SEEN_SO_NEGATIVO: &str = "
DELETE FROM imdb_seen WHERE EXISTS (
    SELECT 1 FROM imdb_ratings r WHERE r.kind = imdb_seen.kind AND r.k = imdb_seen.k
);
";

/// Migração 6: listas rápidas e busca por FTS5.
///
/// * `idx_*_pos`: ordem do provedor sem categoria (paginação por cursor `position > ?` sem
///   ordenar o catálogo inteiro).
/// * `fts_*`: índice de busca por tipo (nome dobrado: minúsculas, sem acento e pontuação;
///   tokenizador `unicode61 remove_diacritics 2`, prefixos de 2 a 4 letras indexados). `sx` é o
///   `rowid` da fonte e `pos` a `position` do item na geração atual. Preenchido por
///   `Store::rebuild_search` (precisa da função SQL `fold`).
/// * `needs_reclass`: bancos com fontes M3U importadas só como canais são reclassificados em
///   filmes/séries/episódios na próxima abertura (`Store::reclassify_m3u`), sem rede.
const V6_LISTAS_RAPIDAS_E_BUSCA: &str = "
CREATE INDEX idx_channels_pos ON channels (source_id, generation, position);
CREATE INDEX idx_vod_pos ON vod (source_id, generation, position);
CREATE INDEX idx_series_pos ON series (source_id, generation, position);
CREATE VIRTUAL TABLE fts_live USING fts5(
    name, sx UNINDEXED, pos UNINDEXED,
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3 4');
CREATE VIRTUAL TABLE fts_vod USING fts5(
    name, sx UNINDEXED, pos UNINDEXED,
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3 4');
CREATE VIRTUAL TABLE fts_series USING fts5(
    name, sx UNINDEXED, pos UNINDEXED,
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3 4');
INSERT OR REPLACE INTO settings (key, value)
    SELECT 'needs_reclass', '1' WHERE EXISTS (
        SELECT 1 FROM channels c JOIN sources s ON s.id = c.source_id
        WHERE s.kind IN ('m3u_url', 'm3u_file'));
INSERT OR REPLACE INTO settings (key, value)
    SELECT 'needs_fts', '1' WHERE EXISTS (SELECT 1 FROM sources);
";

/// Migração 7: confirmação pela capa (TMDb). Uma linha por item conferido (chave `título|ano`):
/// `tmdb_id = 0` é o cache negativo ("capa não encontrada"); `ph` é o hash do arquivo da capa
/// (se a capa mudar, o item é conferido de novo); `by` = 1 (capa); `applied` = 0 enquanto o
/// `imdb_id` ainda não foi aplicado a `imdb_ratings`.
const V7_CONFIRMACAO_PELA_CAPA: &str = "
CREATE TABLE tmdb_matches (
    kind    TEXT NOT NULL,        -- 'm' filme, 's' série
    k       TEXT NOT NULL,        -- chave `título|ano`
    tmdb_id INTEGER NOT NULL DEFAULT 0,
    imdb_id TEXT NOT NULL DEFAULT '',
    ph      INTEGER NOT NULL,
    at      INTEGER NOT NULL DEFAULT 0,
    by      INTEGER NOT NULL DEFAULT 0,
    applied INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, k)
) WITHOUT ROWID;
";

/// Curtidas locais por perfil e título; o valor neutro não ocupa uma linha.
const V8_PREFERENCIAS: &str = "
CREATE TABLE preferences (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    item_key TEXT NOT NULL,
    vote INTEGER NOT NULL CHECK(vote IN (-1, 1)),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(profile_id, source_id, kind, item_key)
) WITHOUT ROWID;
";

/// Migração 9: múltiplas fontes de EPG com prioridade, ajuste de fuso por fonte,
/// vínculos manuais canal↔EPG, cache de vínculos e lista de desejos persistida.
const V9_EPG_ROBUSTO: &str = "
CREATE TABLE epg_sources (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    url             TEXT NOT NULL,
    origin          TEXT NOT NULL,
    priority        INTEGER NOT NULL,
    enabled         INTEGER NOT NULL DEFAULT 1,
    offset_minutes  INTEGER NOT NULL DEFAULT 0,
    last_loaded_at  INTEGER,
    channel_count   INTEGER NOT NULL DEFAULT 0,
    programme_count INTEGER NOT NULL DEFAULT 0,
    last_error      TEXT
);

CREATE TABLE epg_source_channels (
    epg_source_id TEXT NOT NULL REFERENCES epg_sources(id) ON DELETE CASCADE,
    id            TEXT NOT NULL,
    display_names TEXT NOT NULL,
    icon          TEXT,
    PRIMARY KEY (epg_source_id, id)
) WITHOUT ROWID;

CREATE TABLE epg_source_programmes (
    epg_source_id TEXT NOT NULL REFERENCES epg_sources(id) ON DELETE CASCADE,
    channel_id    TEXT NOT NULL,
    start         INTEGER NOT NULL,
    stop          INTEGER NOT NULL,
    title         TEXT NOT NULL,
    desc          TEXT,
    category      TEXT,
    PRIMARY KEY (epg_source_id, channel_id, start)
) WITHOUT ROWID;
CREATE INDEX idx_epg_src_prog_stop ON epg_source_programmes (epg_source_id, channel_id, stop);

CREATE TABLE epg_channel_overrides (
    source_id      TEXT NOT NULL,
    channel_id     TEXT NOT NULL,
    epg_source_id  TEXT,
    epg_channel_id TEXT NOT NULL,
    PRIMARY KEY (source_id, channel_id)
) WITHOUT ROWID;

CREATE TABLE epg_channel_bindings (
    source_id      TEXT NOT NULL,
    channel_id     TEXT NOT NULL,
    epg_source_id  TEXT NOT NULL,
    epg_channel_id TEXT NOT NULL,
    rule           TEXT NOT NULL,
    timeshift_secs INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source_id, channel_id)
) WITHOUT ROWID;

CREATE TABLE epg_wishlist (
    profile_id   INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    keyword_norm TEXT NOT NULL,
    keyword      TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (profile_id, keyword_norm)
) WITHOUT ROWID;

CREATE TABLE epg_wishlist_seen (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    alert_key  TEXT NOT NULL,
    seen_at    INTEGER NOT NULL,
    PRIMARY KEY (profile_id, alert_key)
) WITHOUT ROWID;
";

/// Migração 10: cache local de metadados ricos (Xtream + TMDb) com limite LRU.
const V10_METADADOS: &str = "
CREATE TABLE media_metadata (
    kind         TEXT NOT NULL,
    source_id    TEXT NOT NULL,
    item_id      TEXT NOT NULL,
    tmdb_id      INTEGER,
    fetched_at   INTEGER NOT NULL,
    accessed_at  INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    PRIMARY KEY (kind, source_id, item_id)
) WITHOUT ROWID;
CREATE INDEX idx_media_metadata_lru ON media_metadata (accessed_at);
";

/// Índices para reaplicar o arquivo diário aos IDs conhecidos, com e sem nota.
const V11_IMDB_IDS: &str = "
CREATE INDEX idx_tmdb_matches_imdb ON tmdb_matches (imdb_id);
CREATE INDEX idx_imdb_ratings_imdb ON imdb_ratings (imdb_id);
";

const V12_EPG_SCANS: &str = "
CREATE TABLE epg_channel_scans (
    source_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    PRIMARY KEY (source_id, channel_id)
) WITHOUT ROWID;
";

/// Migração 13: gosto compacto por título (gêneros, elenco e direção dos detalhes já recebidos).
const V13_GOSTO_POR_TITULO: &str = "
CREATE TABLE item_taste (
    kind      TEXT NOT NULL,
    source_id TEXT NOT NULL,
    item_id   TEXT NOT NULL,
    genres    TEXT NOT NULL,
    cast_ids  TEXT NOT NULL,
    directors TEXT NOT NULL,
    seen_at   INTEGER NOT NULL,
    PRIMARY KEY (kind, source_id, item_id)
) WITHOUT ROWID;
CREATE INDEX idx_item_taste_seen ON item_taste (seen_at);
";

/// Migração 14: chave `tkey` persistida em `vod`/`series` para agrupamento de versões sem varredura em Rust.
/// Linhas antigas ficam com `tkey IS NULL` e são preenchidas em lotes incrementais (`needs_tkey`).
const V14_TKEY_VERSOES: &str = "
ALTER TABLE vod ADD COLUMN tkey INTEGER;
ALTER TABLE series ADD COLUMN tkey INTEGER;
CREATE INDEX idx_vod_tkey ON vod (source_id, generation, tkey, position) WHERE tkey IS NOT NULL AND tkey != 0;
CREATE INDEX idx_series_tkey ON series (source_id, generation, tkey, position) WHERE tkey IS NOT NULL AND tkey != 0;
INSERT OR REPLACE INTO settings (key, value)
    SELECT 'needs_tkey', '1' WHERE EXISTS (SELECT 1 FROM vod) OR EXISTS (SELECT 1 FROM series);
";

/// Migração 15: marcas pré-calculadas de linhas repetidas (`web_dups`) e índices parciais para `backfill_tkey_step`.
const V15_WEB_DUPS: &str = "
CREATE TABLE web_dups (
    scope       TEXT NOT NULL,
    kind        TEXT NOT NULL,
    source_id   TEXT NOT NULL,
    position    INTEGER NOT NULL,
    same_cat    INTEGER NOT NULL,
    category_id TEXT,
    rkey        TEXT,
    PRIMARY KEY (scope, kind, source_id, position)
) WITHOUT ROWID;
CREATE INDEX idx_vod_null_tkey ON vod (source_id, generation, position) WHERE tkey IS NULL;
CREATE INDEX idx_series_null_tkey ON series (source_id, generation, position) WHERE tkey IS NULL;
";

/// Migração 16: acrescenta colunas de nota mínima em `web_dups` e índices auxiliares de ordenação por nota (`V15` preservada intacta).
const V16_WEB_DUPS_NOTAS: &str = "
DROP TABLE IF EXISTS web_dups;
CREATE TABLE web_dups (
    scope            TEXT NOT NULL,
    kind             TEXT NOT NULL,
    source_id        TEXT NOT NULL,
    position         INTEGER NOT NULL,
    same_cat         INTEGER NOT NULL,
    category_id      TEXT,
    self_r10         INTEGER NOT NULL DEFAULT -1,
    prev_max_r10     INTEGER NOT NULL DEFAULT -1,
    cat_prev_max_r10 INTEGER NOT NULL DEFAULT -1,
    PRIMARY KEY (scope, kind, source_id, position)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_vod_null_tkey ON vod (source_id, generation, position) WHERE tkey IS NULL;
CREATE INDEX IF NOT EXISTS idx_series_null_tkey ON series (source_id, generation, position) WHERE tkey IS NULL;
CREATE INDEX IF NOT EXISTS idx_imdb_ratings_order ON imdb_ratings (kind, rating10 DESC, votes DESC, k);
CREATE INDEX IF NOT EXISTS idx_vod_rkey ON vod (source_id, generation, rkey, position) WHERE rkey IS NOT NULL AND rkey != '';
CREATE INDEX IF NOT EXISTS idx_series_rkey ON series (source_id, generation, rkey, position) WHERE rkey IS NOT NULL AND rkey != '';
DROP INDEX IF EXISTS idx_vod_pos;
CREATE INDEX idx_vod_pos ON vod (source_id, generation, position, rkey);
DROP INDEX IF EXISTS idx_series_pos;
CREATE INDEX idx_series_pos ON series (source_id, generation, position, rkey);
";

const V17_SERIES_ASSISTIDAS: &str = "
CREATE TABLE recommendation_watched_series (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    item_key TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (profile_id, source_id, item_key)
) WITHOUT ROWID;
";

/// Migração 18: gravações e agendamentos por perfil.
const V18_GRAVACOES: &str = "
CREATE TABLE recordings (
    id               TEXT PRIMARY KEY,
    profile_id       INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id        TEXT NOT NULL,
    channel_id       TEXT NOT NULL,
    channel_name     TEXT NOT NULL,
    program_title    TEXT,
    started_at       INTEGER NOT NULL,
    scheduled_end_at INTEGER,
    duration_secs    INTEGER NOT NULL DEFAULT 0,
    file_path        TEXT NOT NULL DEFAULT '',
    size_bytes       INTEGER NOT NULL DEFAULT 0,
    status           TEXT NOT NULL,
    format           TEXT NOT NULL DEFAULT 'ts',
    error            TEXT,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE INDEX idx_recordings_profile ON recordings (profile_id, started_at DESC, created_at DESC);
";

/// Migração 19: histórico de recomendações por perfil (série, filme e episódio sem gravar progresso);
/// absorve `recommendation_watched_series`.
const V19_HISTORICO_RECOMENDACOES: &str = "
CREATE TABLE recommendation_history (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('vod', 'series', 'episode')),
    item_key TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (profile_id, source_id, kind, item_key)
) WITHOUT ROWID;
INSERT OR IGNORE INTO recommendation_history (profile_id, source_id, kind, item_key, updated_at)
SELECT profile_id, source_id, 'series', item_key, updated_at FROM recommendation_watched_series;
DROP TABLE recommendation_watched_series;
";

/// Lista ordenada de migrações; a versão do esquema é o tamanho do prefixo aplicado.
pub const MIGRATIONS: &[&str] = &[
    V1_CATALOGO,
    V2_USUARIO_E_EPG,
    V3_NOTAS_IMDB,
    V4_CATALOGO_COMPACTO,
    V5_SEEN_SO_NEGATIVO,
    V6_LISTAS_RAPIDAS_E_BUSCA,
    V7_CONFIRMACAO_PELA_CAPA,
    V8_PREFERENCIAS,
    V9_EPG_ROBUSTO,
    V10_METADADOS,
    V11_IMDB_IDS,
    V12_EPG_SCANS,
    V13_GOSTO_POR_TITULO,
    V14_TKEY_VERSOES,
    V15_WEB_DUPS,
    V16_WEB_DUPS_NOTAS,
    V17_SERIES_ASSISTIDAS,
    V18_GRAVACOES,
    V19_HISTORICO_RECOMENDACOES,
];

/// Passos em Rust que rodam logo depois do SQL da migração de mesmo índice, na mesma transação.
type Hook = fn(&rusqlite::Transaction<'_>) -> Result<(), StoreError>;
const HOOKS: &[Option<Hook>] = &[
    None,
    None,
    None,
    Some(compact_legacy_rows),
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    Some(crate::taste::backfill),
    None,
    None,
    None,
    None,
];

/// Versão mais recente do esquema.
pub const LATEST_VERSION: u32 = MIGRATIONS.len() as u32;

/// Versão atual do banco (`PRAGMA user_version`).
pub fn current_version(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Aplica as migrações pendentes até a versão mais recente.
pub fn migrate(conn: &mut Connection) -> Result<u32, StoreError> {
    migrate_to(conn, LATEST_VERSION)
}

/// Aplica migrações até `target` (inclusive). Cada passo roda em transação própria, junto
/// com a atualização de `user_version`; uma falha deixa o banco na última versão consistente.
pub fn migrate_to(conn: &mut Connection, target: u32) -> Result<u32, StoreError> {
    let mut version = current_version(conn)?;
    if version > LATEST_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: version,
            supported: LATEST_VERSION,
        });
    }
    let target = target.min(LATEST_VERSION);
    while version < target {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATIONS[version as usize])?;
        if let Some(Some(hook)) = HOOKS.get(version as usize) {
            hook(&tx)?;
        }
        // `PRAGMA user_version` não aceita parâmetros; o valor é um inteiro nosso.
        tx.execute_batch(&format!("PRAGMA user_version = {}", version + 1))?;
        tx.commit()?;
        version += 1;
    }
    Ok(version)
}

/// Converte as linhas gravadas antes da migração 4 para o formato compacto: prefixos de URL em
/// `url_prefixes` e `''` no lugar de `grp`/`tvg_name` repetidos. Idempotente por linha (só toca
/// as que ainda não têm prefixo).
fn compact_legacy_rows(tx: &rusqlite::Transaction<'_>) -> Result<(), StoreError> {
    use crate::prefix::Prefixes;
    use rusqlite::params;

    tx.execute_batch(
        "UPDATE channels SET grp = '' WHERE grp IS NOT NULL AND grp = category_id;
         UPDATE channels SET tvg_name = '' WHERE tvg_name IS NOT NULL AND tvg_name = name;",
    )?;
    // (tabela, coluna de chave extra além de `id`, colunas (texto, prefixo))
    let plan: &[(&str, &[(&str, &str)])] = &[
        ("channels", &[("url", "url_pfx"), ("logo", "logo_pfx")]),
        ("vod", &[("url", "url_pfx"), ("cover", "cover_pfx")]),
        ("series", &[("cover", "cover_pfx")]),
        ("episodes", &[("url", "url_pfx")]),
    ];
    const BATCH: i64 = 5000;
    for (table, cols) in plan {
        let groups: Vec<(String, i64)> = {
            let mut st = tx.prepare(&format!(
                "SELECT DISTINCT source_id, generation FROM {table}"
            ))?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let select_cols: String = cols.iter().map(|(t, _)| format!(", {t}")).collect();
        let sets: String = cols
            .iter()
            .enumerate()
            .map(|(i, (t, p))| format!("{t} = ?{}, {p} = ?{}", 4 + 2 * i, 5 + 2 * i))
            .collect::<Vec<_>>()
            .join(", ");
        for (source_id, gen) in groups {
            let mut prefixes = Prefixes::load(tx, &source_id, gen)?;
            let mut last = String::new();
            loop {
                let batch: Vec<(String, Vec<Option<String>>)> = {
                    let mut st = tx.prepare(&format!(
                        "SELECT id{select_cols} FROM {table}
                         WHERE source_id = ?1 AND generation = ?2 AND id > ?3
                         ORDER BY id LIMIT {BATCH}"
                    ))?;
                    let rows = st.query_map(params![source_id, gen, last], |r| {
                        let mut v = Vec::with_capacity(cols.len());
                        for i in 0..cols.len() {
                            v.push(r.get::<_, Option<String>>(1 + i)?);
                        }
                        Ok((r.get::<_, String>(0)?, v))
                    })?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                let Some((end, _)) = batch.last() else { break };
                last = end.clone();
                let mut up = tx.prepare(&format!(
                    "UPDATE {table} SET {sets} WHERE source_id = ?1 AND generation = ?2 AND id = ?3"
                ))?;
                for (id, texts) in &batch {
                    let mut args: Vec<rusqlite::types::Value> =
                        vec![source_id.clone().into(), gen.into(), id.clone().into()];
                    for t in texts {
                        match t {
                            Some(t) => {
                                let (pid, suffix) = prefixes.intern(t);
                                args.push(suffix.to_string().into());
                                args.push(pid.into());
                            }
                            None => {
                                args.push(rusqlite::types::Value::Null);
                                args.push(0i64.into());
                            }
                        }
                    }
                    up.execute(rusqlite::params_from_iter(args))?;
                }
            }
            prefixes.save(tx, &source_id, gen)?;
        }
    }
    Ok(())
}
