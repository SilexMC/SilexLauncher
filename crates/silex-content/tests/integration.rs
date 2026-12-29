//! `silex-content` 单入口集成测试套件（与 `src/` 模块树 1:1 镜像）。

#![allow(clippy::expect_used, clippy::unwrap_used)]

mod integration {
    mod cache;
    mod common;
    mod error;
    mod mcmod;
    mod modpack;
    mod modrinth;
    mod store;
}
