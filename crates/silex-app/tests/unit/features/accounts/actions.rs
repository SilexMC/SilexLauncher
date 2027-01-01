//! 账号刷新时远端皮肤 URL 主动同步与容错白盒单元测试。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use silex_core::auth::{
    AccountKind, AccountService, AccountStore, AccountSummary, AccountsIndex, InMemoryVault,
};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

use super::refresh_online_account_skin_url;

/// 临时测试目录 RAII 守卫。
struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("创建临时测试目录失败");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// 最小 Base64 编码工具，用于构造测试用 Yggdrasil `textures` 属性值。
fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 启动一次性本地 HTTP 服务并返回绑定基址。
async fn spawn_one_shot_http_server(status_line: &'static str, body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定本地测试端口失败");
    let addr = listener.local_addr().expect("读取本地监听地址失败");
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut req_buf = [0u8; 1024];
            drop(stream.read(&mut req_buf).await);
            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            drop(stream.write_all(resp.as_bytes()).await);
            drop(stream.shutdown().await);
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn refresh_online_account_skin_url_persists_remote_url_and_tolerates_errors() {
    let temp = TempDirGuard::new("silex-refresh-skin-url");
    let store = AccountStore::new(temp.0.join("accounts.toml"));

    let record_id = Uuid::new_v4();
    let profile_uuid = Uuid::new_v4();
    let new_skin_url = "https://textures.example/new-skin.png";
    let textures_payload = serde_json::json!({
        "textures": {
            "SKIN": {
                "url": new_skin_url
            }
        }
    })
    .to_string();
    let profile_body = serde_json::json!({
        "id": profile_uuid.simple().to_string(),
        "name": "YggUser",
        "properties": [{
            "name": "textures",
            "value": encode_base64(textures_payload.as_bytes())
        }]
    })
    .to_string();

    let ok_api_root = spawn_one_shot_http_server("200 OK", profile_body).await;
    let initial_account = AccountSummary {
        record_id,
        username: "YggUser".to_owned(),
        profile_uuid,
        kind: AccountKind::Yggdrasil {
            api_root: ok_api_root,
            prefetched_base64: None,
        },
        skin_url: Some("https://textures.example/old-skin.png".to_owned()),
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    store
        .save(&AccountsIndex {
            active_account_id: Some(record_id),
            accounts: vec![initial_account.clone()],
        })
        .expect("写入测试账号索引失败");

    let mut svc = AccountService::with_vault(store.clone(), Arc::new(InMemoryVault::new()));
    let client =
        build_http_client(&HttpClientOptions::default()).expect("构建测试 HTTP 客户端失败");

    // 远端返回新皮肤 URL 时应主动落盘更新
    refresh_online_account_skin_url(&mut svc, &initial_account, &client).await;
    let updated = svc
        .load_index()
        .expect("读取更新后的账号索引失败")
        .index
        .find(record_id)
        .cloned()
        .expect("应找到测试账号");
    assert_eq!(updated.skin_url.as_deref(), Some(new_skin_url));

    // 远端返回 500 时不得报错或清空既有 skin_url
    let err_api_root =
        spawn_one_shot_http_server("500 Internal Server Error", "{}".to_owned()).await;
    let failing_account = AccountSummary {
        kind: AccountKind::Yggdrasil {
            api_root: err_api_root,
            prefetched_base64: None,
        },
        ..updated.clone()
    };
    refresh_online_account_skin_url(&mut svc, &failing_account, &client).await;
    let after_err = svc
        .load_index()
        .expect("读取故障后的账号索引失败")
        .index
        .find(record_id)
        .cloned()
        .expect("应保留测试账号");
    assert_eq!(after_err.skin_url.as_deref(), Some(new_skin_url));
}
