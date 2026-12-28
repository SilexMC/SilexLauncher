//! Mojang `<version>.json` 中的 `rules`（操作系统、架构、系统版本与特性开关）判定引擎。

mod eval;
mod pattern;

pub use eval::{OsArch, OsName, Rule, RuleAction, RuleContext, RuleOs, evaluate_rules};
