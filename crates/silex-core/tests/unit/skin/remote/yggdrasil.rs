use serde_json::json;

use super::parse_uploadable_skin;

#[test]
fn parses_uploadable_textures_according_to_authlib_injector_spec() {
    let both = vec![json!({ "name": "uploadableTextures", "value": "skin,cape" })];
    assert!(parse_uploadable_skin(&both));

    let spaced = vec![json!({ "name": "uploadableTextures", "value": " CAPE , SKIN " })];
    assert!(parse_uploadable_skin(&spaced));

    let cape_only = vec![json!({ "name": "uploadableTextures", "value": "cape" })];
    assert!(!parse_uploadable_skin(&cape_only));

    let absent = vec![json!({ "name": "textures", "value": "eyJ0ZXh0dXJlcyI6e319" })];
    assert!(!parse_uploadable_skin(&absent));

    assert!(!parse_uploadable_skin(&[]));
}
