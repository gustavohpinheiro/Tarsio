// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! A5 — Construção de URLs de catch-up/timeshift (`default`, `append`, `shift`, `flussonic`, `xc`).

use thiserror::Error;
use url::Url;

use crate::model::{CatchupConfig, CatchupMode, Channel, Programme};
use crate::timeutil::{to_civil, Civil};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CatchupError {
    /// O programa começou antes da janela `catchup-days`.
    #[error("programa fora da janela de arquivo ({age_secs} s de idade; máximo {window_secs} s)")]
    OutOfWindow { age_secs: i64, window_secs: i64 },
    #[error("o programa ainda não começou")]
    NotYetAired,
    #[error("catch-up desativado para este canal (catchup-days = 0)")]
    Disabled,
    #[error("o modo de catch-up exige `catchup-source`")]
    MissingSource,
    #[error("URL de canal incompatível com o modo de catch-up: {0}")]
    UnsupportedUrl(String),
    #[error("URL de catch-up inválida: {0}")]
    InvalidUrl(String),
}

fn component(c: &Civil, ch: char) -> Option<String> {
    Some(match ch {
        'Y' => format!("{:04}", c.year),
        'm' => format!("{:02}", c.month),
        'd' => format!("{:02}", c.day),
        'H' => format!("{:02}", c.hour),
        'M' => format!("{:02}", c.minute),
        'S' => format!("{:02}", c.second),
        _ => return None,
    })
}

fn format_time(ts: i64, fmt: &str) -> String {
    let c = to_civil(ts);
    fmt.chars()
        .map(|ch| component(&c, ch).unwrap_or_else(|| ch.to_string()))
        .collect()
}

fn eval_placeholder(inner: &str, start: i64, stop: i64, now: i64) -> Option<String> {
    let (name, arg) = match inner.split_once(':') {
        Some((n, a)) => (n, Some(a)),
        None => (inner, None),
    };
    let time = |ts: i64| match arg {
        Some(f) => format_time(ts, f),
        None => ts.to_string(),
    };
    let divisor = || {
        arg.and_then(|a| a.trim().parse::<i64>().ok())
            .filter(|d| *d != 0)
    };
    match name {
        "utc" | "start" => Some(time(start)),
        "utcend" | "end" => Some(time(stop)),
        "lutc" | "now" | "timestamp" => Some(time(now)),
        "duration" => Some(
            (stop - start)
                .div_euclid(divisor().unwrap_or(1))
                .to_string(),
        ),
        "offset" => Some((now - start).div_euclid(divisor().unwrap_or(1)).to_string()),
        "Y" | "m" | "d" | "H" | "M" | "S" if arg.is_none() => {
            component(&to_civil(start), name.chars().next()?)
        }
        _ => None,
    }
}

/// Substitui marcadores `{x}` e `${x}`. Marcadores desconhecidos
/// (por exemplo `{catchup-id}`) são mantidos como estão.
pub fn render_template(tpl: &str, start: i64, stop: i64, now: i64) -> String {
    let mut out = String::with_capacity(tpl.len() + 16);
    let mut rest = tpl;
    while let Some(i) = rest.find(['{', '$']) {
        let (before, after) = rest.split_at(i);
        out.push_str(before);
        let (dollar, body) = match after.strip_prefix("${") {
            Some(b) => (true, b),
            None => match after.strip_prefix('{') {
                Some(b) => (false, b),
                None => {
                    out.push('$');
                    rest = &after[1..];
                    continue;
                }
            },
        };
        match body.find('}') {
            Some(j) => match eval_placeholder(&body[..j], start, stop, now) {
                Some(v) => out.push_str(&v),
                None => {
                    out.push_str(if dollar { "${" } else { "{" });
                    out.push_str(&body[..=j]);
                }
            },
            None => {
                out.push_str(after);
                return out;
            }
        }
        rest = &body[body.find('}').map_or(body.len(), |j| j + 1)..];
    }
    out.push_str(rest);
    out
}

fn append_query(base: &str, extra: &str) -> String {
    let extra_trim = extra.trim_start_matches(['?', '&']);
    let has_marker = extra.starts_with('?') || extra.starts_with('&');
    if base.contains('?') {
        format!("{base}&{extra_trim}")
    } else if has_marker || extra.contains('=') {
        format!("{base}?{extra_trim}")
    } else {
        format!("{base}{extra}")
    }
}

fn raw_segments(u: &Url) -> Vec<String> {
    u.path()
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn flussonic(channel_url: &str, start: i64, dur: i64) -> Result<String, CatchupError> {
    let u = Url::parse(channel_url).map_err(|e| CatchupError::InvalidUrl(e.to_string()))?;
    let mut segs = raw_segments(&u);
    match segs.pop() {
        Some(last) if last.contains('.') => {
            // `canal/index.m3u8` → diretório `canal`; `canal.m3u8` → `canal`
            if segs.is_empty() {
                segs.push(
                    last.rsplit_once('.')
                        .map_or(last.clone(), |(s, _)| s.to_string()),
                );
            }
        }
        Some(last) => segs.push(last),
        None => return Err(CatchupError::UnsupportedUrl(channel_url.to_string())),
    }
    segs.push(format!("archive-{start}-{dur}.m3u8"));
    let mut s = format!("{}/{}", u.origin().ascii_serialization(), segs.join("/"));
    if let Some(q) = u.query() {
        s.push('?');
        s.push_str(q);
    }
    Ok(s)
}

fn xtream_timeshift(
    channel_url: &str,
    start: i64,
    dur_min: i64,
    offset: i32,
) -> Result<String, CatchupError> {
    let u = Url::parse(channel_url).map_err(|e| CatchupError::InvalidUrl(e.to_string()))?;
    let mut segs = raw_segments(&u);
    let unsupported = || CatchupError::UnsupportedUrl(channel_url.to_string());
    if segs.len() < 3 {
        return Err(unsupported());
    }
    let file = segs.pop().ok_or_else(unsupported)?;
    let pass = segs.pop().ok_or_else(unsupported)?;
    let user = segs.pop().ok_or_else(unsupported)?;
    if segs.last().map(String::as_str) == Some("live") {
        segs.pop();
    }
    let c = to_civil(start + offset as i64);
    let stamp = format!(
        "{:04}-{:02}-{:02}:{:02}-{:02}",
        c.year, c.month, c.day, c.hour, c.minute
    );
    let mut parts = segs;
    parts.extend([
        "timeshift".to_string(),
        user,
        pass,
        dur_min.to_string(),
        stamp,
        file,
    ]);
    Ok(format!(
        "{}/{}",
        u.origin().ascii_serialization(),
        parts.join("/")
    ))
}

/// Monta a URL de reprodução de um programa passado.
///
/// `now` e os instantes do programa são Unix UTC. Erros: [`CatchupError::OutOfWindow`] se
/// o início do programa excede `cfg.days` dias; [`CatchupError::Disabled`] se `days == 0`.
pub fn build_catchup_url(
    channel: &Channel,
    programme: &Programme,
    now: i64,
    cfg: &CatchupConfig,
) -> Result<Url, CatchupError> {
    if cfg.days == 0 {
        return Err(CatchupError::Disabled);
    }
    let (start, stop) = (programme.start, programme.stop);
    if start > now {
        return Err(CatchupError::NotYetAired);
    }
    let window = cfg.days as i64 * 86_400;
    if now - start > window {
        return Err(CatchupError::OutOfWindow {
            age_secs: now - start,
            window_secs: window,
        });
    }
    let dur = (stop - start).max(0);
    let rendered = cfg
        .source
        .as_deref()
        .map(|s| render_template(s, start, stop, now));

    let raw = match cfg.mode {
        CatchupMode::Default | CatchupMode::Vod => match rendered {
            Some(r) if Url::parse(&r).is_ok() => r,
            Some(r) => append_query(&channel.url, &r),
            None => return Err(CatchupError::MissingSource),
        },
        CatchupMode::Append => {
            append_query(&channel.url, &rendered.ok_or(CatchupError::MissingSource)?)
        }
        CatchupMode::Shift => append_query(&channel.url, &format!("utc={start}&lutc={now}")),
        CatchupMode::Flussonic => flussonic(&channel.url, start, dur)?,
        CatchupMode::Xc => {
            xtream_timeshift(&channel.url, start, (dur + 59) / 60, cfg.server_offset_secs)?
        }
    };
    Url::parse(&raw).map_err(|e| CatchupError::InvalidUrl(format!("{raw}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_a5_template_desconhecido_preservado() {
        assert_eq!(
            render_template("a{catchup-id}b${start}", 5, 9, 1),
            "a{catchup-id}b5"
        );
        assert_eq!(render_template("{utc:YmdHM}", 0, 0, 0), "197001010000");
    }
}
