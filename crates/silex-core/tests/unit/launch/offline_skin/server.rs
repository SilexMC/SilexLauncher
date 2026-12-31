use super::*;

#[tokio::test]
async fn serves_metadata_profile_and_skin_texture() {
    let uuid = Uuid::new_v4();
    let png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    let server = OfflineSkinServer::start(OfflineSkinProfile {
        username: "PaperKoi".to_string(),
        profile_uuid: uuid,
        skin_sha256: "abcdef0123456789".to_string(),
        skin_png_bytes: Arc::new(png.clone()),
        variant: SkinModelVariant::Slim,
    })
    .await;
    assert!(server.is_ok());
    let Ok(server) = server else { return };

    let client = reqwest::Client::default();

    // 1. Metadata root
    let meta_resp = client.get(server.api_root()).send().await;
    assert!(meta_resp.is_ok());
    let Ok(meta_resp) = meta_resp else { return };
    assert_eq!(meta_resp.status(), reqwest::StatusCode::OK);
    let meta_json: serde_json::Value = meta_resp.json().await.unwrap_or_default();
    assert_eq!(meta_json["skinDomains"], json!(["127.0.0.1", "localhost"]));

    // 2. Session profile
    let profile_url = format!(
        "{}/sessionserver/session/minecraft/profile/{}?unsigned=false",
        server.api_root(),
        uuid.simple()
    );
    let prof_resp = client.get(&profile_url).send().await;
    assert!(prof_resp.is_ok());
    let Ok(prof_resp) = prof_resp else { return };
    assert_eq!(prof_resp.status(), reqwest::StatusCode::OK);
    let prof_json: serde_json::Value = prof_resp.json().await.unwrap_or_default();
    assert_eq!(prof_json["name"], "PaperKoi");
    assert_eq!(prof_json["properties"][0]["name"], "textures");

    // 3. Texture PNG bytes
    let tex_url = format!("{}/textures/abcdef0123456789.png", server.api_root());
    let tex_resp = client.get(&tex_url).send().await;
    assert!(tex_resp.is_ok());
    let Ok(tex_resp) = tex_resp else { return };
    assert_eq!(tex_resp.status(), reqwest::StatusCode::OK);
    let bytes = tex_resp.bytes().await.unwrap_or_default();
    assert_eq!(bytes.as_ref(), png.as_slice());

    // 4. Unknown profile -> 204
    let other_url = format!(
        "{}/sessionserver/session/minecraft/profile/{}",
        server.api_root(),
        Uuid::new_v4().simple()
    );
    let other_resp = client.get(&other_url).send().await;
    assert!(other_resp.is_ok());
    if let Ok(resp) = other_resp {
        assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
    }
}
