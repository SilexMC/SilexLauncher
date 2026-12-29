# SilexLauncher 统一任务入口（just）
# 查看全部命令：just --list

set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

# 默认列出所有可用命令
default:
    @just --list

# 安装本地 Git Hooks（pre-commit + commit-msg）
setup-hooks:
    git config core.hooksPath .githooks

# 格式化 Rust 与 TOML 代码
fmt:
    cargo fmt --all
    tombi format

# 仅检查 Rust 与 TOML 格式（不修改文件）
fmt-check:
    cargo fmt-check
    tombi format --check

# TOML 静态规范检查
lint-toml:
    tombi lint

# 核心引擎快速验证（跳过 GPUI，适合高频迭代）
check-core:
    cargo check-core

# 核心引擎 Clippy 检查
clippy-core:
    cargo clippy-core

# 核心引擎单元测试
test-core:
    cargo test-core

# 全量 Workspace Clippy 检查
clippy:
    cargo clippy-all

# 全量 Workspace 单元测试
test:
    cargo test-all

# 依赖合规、安全与许可证审计
deny:
    cargo deny check

# 提交前完整门禁（格式 + TOML + Clippy + 单测 + 依赖审计）
gate: fmt-check lint-toml clippy test deny

# 防腐静态门禁（src 零内联测试、零测试文件、生产文件 <= 400 行、crate 根 src/ <= 16、子目录 <= 8 个 .rs 文件，核心、皮肤与宿主 crate 零 mod.rs，且 silex-app/src/features 严格单向无环）
anti-decay:
    @Get-ChildItem -Recurse -Filter *.rs crates/*/src | ForEach-Object { if ($_.Name -eq 'tests.rs' -or $_.Name -like '*_tests.rs') { throw "Test file in src gate failed: $($_.FullName)" }; $c = (Get-Content $_.FullName).Count; $r = Get-Content $_.FullName -Raw; if ($c -gt 400 -or ($r -match '(?s)#\[cfg\(test\)\]\s*mod\s+tests\s*\{')) { throw "Anti-decay gate failed: $($_.FullName) ($c lines)" } }; Get-ChildItem -Directory crates/*/src | ForEach-Object { $n = (Get-ChildItem -File -Filter *.rs $_.FullName).Count; if ($n -gt 16) { throw "Crate root fan-out gate failed: $($_.FullName) ($n files)" } }; Get-ChildItem -Directory -Recurse crates/*/src, crates/*/tests | ForEach-Object { $n = (Get-ChildItem -File -Filter *.rs $_.FullName).Count; if ($n -gt 8) { throw "Directory fan-out gate failed: $($_.FullName) ($n files)" } }; Get-ChildItem -Recurse -Filter mod.rs crates/silex-core/src, crates/silex-core/tests, crates/silex-skin/src, crates/silex-skin/tests, crates/silex-app/src, crates/silex-app/tests | ForEach-Object { throw "mod.rs gate failed: $($_.FullName)" }; $root = (Resolve-Path crates/silex-app/src/features).Path + [IO.Path]::DirectorySeparatorChar; $adj = @{}; Get-ChildItem -Recurse -Filter *.rs crates/silex-app/src/features | ForEach-Object { $rel = $_.FullName.Substring($root.Length); $src = ($rel -split '[\\/]')[0] -replace '\.rs$',''; if (-not $adj.ContainsKey($src)) { $adj[$src] = New-Object System.Collections.Generic.HashSet[string] }; Select-String -Path $_.FullName -Pattern 'crate::features::([a-z_]+)' -AllMatches | ForEach-Object { foreach ($m in $_.Matches) { $dst = $m.Groups[1].Value; if ($dst -ne $src) { [void]$adj[$src].Add($dst) } } } }; $color = @{}; function Visit-Feature($u, $path) { $color[$u] = 1; if ($adj.ContainsKey($u)) { foreach ($v in $adj[$u]) { if ($color[$v] -eq 1) { throw "Feature DAG cycle detected: $($path -join ' -> ') -> $v" }; if ($color[$v] -ne 2) { Visit-Feature $v ($path + $v) } } }; $color[$u] = 2 }; foreach ($k in @($adj.Keys)) { if ($color[$k] -ne 2) { Visit-Feature $k @($k) } }; Write-Output "anti-decay gate passed"

# 启动桌面应用（Debug 模式）
run-app:
    cargo run-app

# 构建 Release 正式发布包（桌面应用）
build-release:
    cargo build --release -p silex-app

# 预览未发布的变更日志
changelog-unreleased:
    git cliff --unreleased

# 重新生成完整 CHANGELOG.md
changelog:
    git cliff -o CHANGELOG.md
