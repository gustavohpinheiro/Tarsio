// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Utilitários de teste compartilhados.

use iptv_core::model::Channel;

pub fn canal(n: u32) -> Channel {
    Channel {
        id: format!("c{n}"),
        source_id: "s1".into(),
        name: format!("Canal {n}"),
        number: Some(n),
        logo: None,
        group: None,
        category_id: None,
        tvg_id: None,
        tvg_name: None,
        tvg_shift: None,
        url: format!("http://exemplo.invalid/{n}.m3u8"),
        catchup: None,
        options: Default::default(),
    }
}
