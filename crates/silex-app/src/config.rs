//! 桌面应用层公开配置（如微软 OAuth 2.0 Public Client ID 解析）。

/// SilexLauncher 官方默认公开 Azure App Client ID（OAuth 2.0 Public Client，非机密）。
pub(crate) const DEFAULT_MICROSOFT_CLIENT_ID: &str = "c7ed5fd1-6fc9-4702-a507-748d25bb1e8b";

/// 按“运行期环境变量 -> 编译期环境变量 -> 官方默认公开 ID”顺序解析微软 Client ID。
#[allow(dead_code)]
pub(crate) fn resolve_microsoft_client_id() -> String {
    if let Ok(runtime_id) = std::env::var("SILEX_MS_CLIENT_ID")
        && !runtime_id.trim().is_empty()
    {
        return runtime_id;
    }
    if let Some(compile_id) = option_env!("SILEX_MS_CLIENT_ID")
        && !compile_id.trim().is_empty()
    {
        return compile_id.to_owned();
    }
    DEFAULT_MICROSOFT_CLIENT_ID.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_client_id_is_non_empty() {
        assert!(!DEFAULT_MICROSOFT_CLIENT_ID.is_empty());
        assert!(!resolve_microsoft_client_id().is_empty());
    }
}
