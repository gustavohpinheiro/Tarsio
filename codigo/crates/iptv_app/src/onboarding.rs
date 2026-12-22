// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Assistente de primeira execução: só o estado dos passos.
//! Deixa explícito que o app NÃO fornece conteúdo e como adicionar uma fonte.

use crate::i18n::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    /// Boas-vindas + aviso de que o app não fornece conteúdo.
    #[default]
    Welcome,
    Language,
    AddSource,
    Done,
}

impl Step {
    pub fn next(self) -> Option<Step> {
        match self {
            Step::Welcome => Some(Step::Language),
            Step::Language => Some(Step::AddSource),
            Step::AddSource => Some(Step::Done),
            Step::Done => None,
        }
    }

    pub fn prev(self) -> Option<Step> {
        match self {
            Step::Welcome => None,
            Step::Language => Some(Step::Welcome),
            Step::AddSource => Some(Step::Language),
            Step::Done => Some(Step::AddSource),
        }
    }

    /// Chaves i18n do título e do corpo do passo.
    pub fn text_keys(self) -> (&'static str, &'static str) {
        match self {
            Step::Welcome => ("onboarding.welcome.title", "onboarding.welcome.body"),
            Step::Language => ("onboarding.language.title", "onboarding.language.body"),
            Step::AddSource => ("onboarding.source.title", "onboarding.source.body"),
            Step::Done => ("onboarding.done.title", "onboarding.done.body"),
        }
    }
}

/// Estado do assistente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Onboarding {
    pub step: Step,
}

impl Onboarding {
    /// Avança um passo; `true` se avançou (`false` no último passo: o assistente deve ser concluído).
    pub fn advance(&mut self) -> bool {
        match self.step.next() {
            Some(s) => {
                self.step = s;
                true
            }
            None => false,
        }
    }

    pub fn back(&mut self) -> bool {
        match self.step.prev() {
            Some(s) => {
                self.step = s;
                true
            }
            None => false,
        }
    }

    pub fn is_last(&self) -> bool {
        self.step.next().is_none()
    }
}

/// Idioma inicial sugerido a partir da localidade do sistema (padrão pt-BR).
pub fn suggested_language(system_tag: &str) -> Lang {
    Lang::parse(system_tag).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_fluxo_onboarding() {
        let mut o = Onboarding::default();
        assert_eq!(o.step, Step::Welcome);
        assert!(!o.back());
        let mut vistos = vec![o.step];
        while o.advance() {
            vistos.push(o.step);
        }
        assert_eq!(
            vistos,
            [Step::Welcome, Step::Language, Step::AddSource, Step::Done]
        );
        assert!(o.is_last());
        assert!(o.back());
        assert_eq!(o.step, Step::AddSource);
        assert_eq!(suggested_language("es-MX"), Lang::Es);
        assert_eq!(suggested_language("fr"), Lang::PtBr);
    }
}
