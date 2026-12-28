//! 正版（Mojang / Microsoft）与外置（Yggdrasil / Authlib-Injector）皮肤与披风远端接口门面。

mod dispatch;
mod mojang;
mod yggdrasil;

pub use self::dispatch::{
    RemoteCape, RemoteProfileSkins, download_cape_texture, download_texture_bytes,
    fetch_remote_profile_skins, upload_skin_to_account,
};
pub use self::mojang::{
    MOJANG_SERVICES_BASE_URL, fetch_microsoft_profile_skins_from, set_microsoft_active_cape,
    set_microsoft_active_cape_at, upload_microsoft_skin_to,
};
pub use self::yggdrasil::{fetch_yggdrasil_profile_skins, upload_yggdrasil_skin};
