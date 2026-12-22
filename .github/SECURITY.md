# 安全政策（Security Policy）

SilexLauncher 高度重视用户账号与凭据安全（如微软 / Yggdrasil 令牌存储与日志脱敏）。

## 报告安全漏洞

**请勿在公开 Issue 或讨论区中披露未修复的安全漏洞。**

如果你发现了安全问题，请通过以下方式私密报告：

- 使用 GitHub 的 [Private Vulnerability Reporting](https://github.com/SilexMC/SilexLauncher/security/advisories/new) 提交安全公告。

请在报告中尽量包含：

1. 漏洞描述与可能的影响范围；
2. 复现步骤或最小示例（**请勿包含真实账号凭据**）；
3. 受影响的版本或 commit；
4. 如有修复建议，欢迎一并提供。

我们会在收到报告后尽快确认、评估并协调修复与发布。

## 代码签名说明

Windows 发行版本计划通过 SignPath Foundation 进行代码签名，并由 GitHub Actions 在受控环境中自动化构建。
