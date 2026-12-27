# 安全政策（Security Policy）

> [English Version](#english-version)

`SilexLauncher` 高度重视用户账号、凭据与本地运行环境的安全。

## 报告安全漏洞

**请勿在公开 Issue 或 Pull Request 中披露未修复的安全漏洞。**

如果你发现了安全问题，请通过以下方式私密报告：

- 使用 GitHub 的 [Private Vulnerability Reporting](https://github.com/SilexMC/SilexLauncher/security/advisories/new) 提交安全公告。

请在报告中尽量包含：

1. 漏洞描述与可能的影响范围；
2. 复现步骤或最小复现示例（**请勿包含真实账号凭据、令牌或个人敏感路径**）；
3. 受影响的版本或 Commit Hash；
4. 如有修复建议或补丁思路，欢迎一并提供。

我们会在收到报告后尽快确认、评估并协调修复与发布。

## 代码签名说明

Windows 正式发行版本计划通过 SignPath Foundation 进行免费开源代码签名，并由 GitHub Actions 在受控环境中自动化构建。详情请参阅 [Code Signing Policy](./CODE_SIGNING_POLICY.md)。

---

<a id="english-version"></a>

# Security Policy

`SilexLauncher` takes the security of user accounts, credentials, and local runtime environments seriously.

## Reporting a Vulnerability

**Please do not disclose unpatched security vulnerabilities in public Issues or Pull Requests.**

If you discover a security issue, please report it privately via:

- GitHub [Private Vulnerability Reporting](https://github.com/SilexMC/SilexLauncher/security/advisories/new).

Please include as much of the following information as possible:

1. A clear description of the vulnerability and its potential impact;
2. Reproduction steps or a minimal proof of concept (**never include real account credentials, access tokens, or sensitive personal paths**);
3. Affected version(s) or commit hash;
4. Any suggested remediation or patch ideas, if available.

We will acknowledge, triage, and coordinate a fix and release as promptly as possible.

## Code Signing

Official Windows releases are planned to be code-signed through the SignPath Foundation open-source signing program and built automatically via GitHub Actions in a controlled environment. See the [Code Signing Policy](./CODE_SIGNING_POLICY.md) for details.
