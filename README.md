<div align="center">
<h1 id="silexlauncher">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/wordmark-dark.svg">
    <img src=".github/assets/wordmark-light.svg" alt="SilexLauncher" width="740">
  </picture>
</h1>
<p>一个高性能、现代化的 Minecraft 启动器</p>
<p>
  <a href="https://github.com/SilexMC/SilexLauncher/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/SilexMC/SilexLauncher/ci.yml?style=flat-square&label=CI" alt="CI"></a>&emsp;
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="License"></a>
</p>
</div>

## 快速开始

环境要求：Rust `stable`（`>= 1.100`，`edition = 2024`），推荐安装 [`just`](https://github.com/casey/just)。Linux 下编译还需系统图形/窗口开发包（详见 [docs/guides/development.md](docs/guides/development.md)）。

```sh
just run-app          # 启动桌面端
just run-cli --help   # 运行核心调试 CLI
just gate             # 运行完整校验门禁（fmt / tombi / clippy / test / deny）
```

## 文档导航

- [docs/README.md](docs/README.md)：工程文档总索引（架构、规范、开发指南与已知坑点）
- [docs/guides/development.md](docs/guides/development.md)：本地开发环境搭建、调试与发布说明
- [CONTRIBUTING](.github/CONTRIBUTING.md) · [CHANGELOG](CHANGELOG.md) · [AGENTS.md](AGENTS.md)

## 免责声明 / Disclaimer

本软件非 Minecraft 官方产品，未获得 Mojang 或 Microsoft 的批准，亦与 Mojang 或 Microsoft 无任何关联。

**NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.**

## 代码签名 / Code Signing

免费代码签名由 [SignPath.io](https://signpath.io/) 提供，证书由 [SignPath Foundation](https://signpath.org/) 签发，详情请参阅[代码签名政策](.github/CODE_SIGNING_POLICY.md#chinese-version)。

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). See our [Code signing policy](.github/CODE_SIGNING_POLICY.md) for details.

