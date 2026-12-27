# Code Signing Policy

> [中文版本](#chinese-version)

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

This document describes how official Windows binaries of **SilexLauncher** (`https://github.com/SilexMC/SilexLauncher`) are built, approved, signed, and verified.

## Scope

- **Signed Artifacts:** Only official Windows x64 release executables (`SilexLauncher-v*-windows-x64.exe`) produced by the public release workflow are code-signed through SignPath.
- **Publisher Identity:** Because the signing certificate is issued to the SignPath Foundation, Windows displays **SignPath Foundation** as the verified publisher.
- **Unsigned Artifacts:** Unofficial builds, local developer builds, pull request artifacts, and non-Windows release artifacts (such as ad-hoc signed macOS `.dmg` bundles and Linux `.AppImage` packages) are not signed with SignPath Foundation certificates.

## Build Provenance and Release Process

- **Automated CI Builds Only:** All signed release binaries are compiled exclusively on GitHub-hosted runners from tagged commits in the public repository via [`.github/workflows/release.yml`](./workflows/release.yml). Binaries built on local developer machines are never submitted for signing.
- **Pre-build Verification:** Every release run enforces automated formatting, lint, and dependency license/advisory checks (`cargo fmt`, `tombi`, and `cargo deny`) prior to compilation.
- **Manual Approval:** Every signing request must be explicitly reviewed and approved before signature issuance, and GitHub Release publication is gated by the protected `release` environment.

## Team Roles and Security

- **Committers and Reviewers:** `@Oppenheymu` (and any maintainers listed in [`.github/CODEOWNERS`](./CODEOWNERS)). All contributions from external contributors must be submitted via Pull Request and reviewed by a team member before being merged.
- **Approvers:** `@Oppenheymu` (repository owner authorized to review and approve release signing requests in SignPath).
- **Multi-Factor Authentication (MFA):** All team members with committer, reviewer, or approver privileges are required to enforce Multi-Factor Authentication (MFA / 2FA) on both GitHub and SignPath.

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

- **No Telemetry or Tracking:** SilexLauncher does not include telemetry, analytics, advertisements, or background user data collection.
- **User-Initiated Network Activity:** Network connections are only established to fulfill user-initiated or user-configured launcher functionality, including:
  - Account authentication (Microsoft OAuth / Xbox Live / Minecraft Services, or user-configured Yggdrasil authentication servers);
  - Downloading Minecraft game files, Java runtimes, mod loaders, and community content (Mojang official servers, user-selected mirrors such as BMCLAPI, Modrinth, and CurseForge);
  - Checking for launcher updates via GitHub Releases when requested or enabled by the user.

## Verifying Signed Binaries

Users can independently verify the authenticity and integrity of official Windows releases:

1. **Digital Signature:** Right-click the downloaded `.exe`, open **Properties → Digital Signatures**, and confirm that **SignPath Foundation** is listed with a valid signature, or run in PowerShell:
   ```powershell
   Get-AuthenticodeSignature .\SilexLauncher-v<version>-windows-x64.exe
   ```
2. **SHA-256 Checksum:** Compare the file hash against the `SHA256SUMS.txt` published on the corresponding GitHub Release page:
   ```powershell
   Get-FileHash -Algorithm SHA256 .\SilexLauncher-v<version>-windows-x64.exe
   ```

## Reporting Security Issues

If you suspect a compromised binary, an unauthorized signature, or a security vulnerability in SilexLauncher or its build pipeline, please report it privately according to [`.github/SECURITY.md`](./SECURITY.md) via GitHub [Private Vulnerability Reporting](https://github.com/SilexMC/SilexLauncher/security/advisories/new).

---

<a id="chinese-version"></a>

# 代码签名政策（Code Signing Policy）

免费开源代码签名由 [SignPath.io](https://signpath.io/) 提供，证书由 [SignPath Foundation](https://signpath.org/) 签发（Free code signing provided by SignPath.io, certificate by SignPath Foundation）。

本政策说明 **SilexLauncher**（`https://github.com/SilexMC/SilexLauncher`）Windows 正式发行版的构建溯源、审批流程、隐私边界与校验方式。

## 签名范围

- **已签名产物**：仅对通过公开仓库发布工作流构建的 Windows x64 正式版可执行文件（`SilexLauncher-v*-windows-x64.exe`）进行 SignPath 代码签名。
- **发布者标识**：由于证书签发给 SignPath Foundation，Windows 将显示 **SignPath Foundation** 为已验证的发布者。
- **未覆盖产物**：非官方构建、开发者本地编译产物、Pull Request 临时产物以及非 Windows 平台产物（如 macOS 临时自签名 `.dmg`、Linux `.AppImage`）不使用 SignPath Foundation 证书签名。

## 构建溯源与发布流程

- **仅限自动化 CI 构建**：所有待签名的正式版二进制均由 GitHub Actions 托管环境根据公开仓库的发布标签通过 [`.github/workflows/release.yml`](./workflows/release.yml) 自动构建，绝不在本地开发机编译或提交签名。
- **构建前质量门禁**：每次发布均在编译前自动执行代码格式、配置校验与依赖合规检查（`cargo fmt`、`tombi`、`cargo deny`）。
- **人工审批**：每次代码签名请求均需人工复核并批准后方可执行签名，GitHub Release 发布亦受 `release` 受保护环境的人工审批门禁控制。

## 团队角色与账号安全

- **提交者与审查者（Committers and Reviewers）**：`@Oppenheymu`（以及后续列于 [`.github/CODEOWNERS`](./CODEOWNERS) 中的维护者）。所有来自外部贡献者的代码变更均须通过 Pull Request 提交，并由团队成员审查后合并。
- **签名审批者（Approvers）**：`@Oppenheymu`（有权在 SignPath 中复核并批准正式版签名请求的仓库所有者）。
- **强制多因素认证（MFA / 2FA）**：所有拥有提交、审查或签名审批权限的团队成员均须在 GitHub 与 SignPath 账号上启用多因素认证。

## 隐私政策与网络行为

本程序不会向其他网络系统传输任何信息，除非用户或安装/操作该程序的人员明确要求（This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it）。

- **无遥测与数据收集**：SilexLauncher 不包含任何遥测、埋点统计、广告或后台用户数据收集行为。
- **用户主动触发的网络通信**：仅在执行用户主动操作或已启用的启动器功能时发起必要网络请求，包括：
  - 账号登录与认证（Microsoft OAuth / Xbox Live / Minecraft 服务，或用户自行配置的 Yggdrasil 认证服务器）；
  - 下载 Minecraft 游戏文件、Java 运行时、模组加载器与社区资源（Mojang 官方源、用户选择的镜像源如 BMCLAPI，以及 Modrinth、CurseForge）；
  - 在用户触发或启用时通过 GitHub Releases 检查启动器版本更新。

## 校验已签名产物

用户可通过以下方式自行验证下载的 Windows 正式版文件：

1. **检查数字签名**：右键点击下载的 `.exe` → **属性 → 数字签名**，确认签名者为 **SignPath Foundation** 且签名有效；或在 PowerShell 中运行：
   ```powershell
   Get-AuthenticodeSignature .\SilexLauncher-v<version>-windows-x64.exe
   ```
2. **校验 SHA-256 摘要**：与对应 GitHub Release 页面附带的 `SHA256SUMS.txt` 进行比对：
   ```powershell
   Get-FileHash -Algorithm SHA256 .\SilexLauncher-v<version>-windows-x64.exe
   ```

## 安全问题报告

如发现疑似被篡改的产物、异常签名或安全漏洞，请勿公开披露，并参照 [`.github/SECURITY.md`](./SECURITY.md) 通过 GitHub [Private Vulnerability Reporting](https://github.com/SilexMC/SilexLauncher/security/advisories/new) 私密报告。
