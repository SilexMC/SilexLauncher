//! 社区详情页多级缓存分流、跨实体版本分组与代次取消竞态白盒单测。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::{Entity, TestAppContext};
use silex_content::cache::CacheLookup;
use silex_content::modrinth::{
    CacheValidators, DependencyPlan, ProjectDetail, ProjectType, ProjectVersion, SearchHit,
};
use silex_core::config::AppConfig;
use silex_core::instance::{
    InstanceConfig, InstanceManifest, InstanceRecord, LoaderKind, LoaderSpec,
};
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::features::community::core::prefetch::HoverHotBundle;
use crate::features::community::core::store::cache::{PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL};
use crate::features::community::{CommunityStoreGlobal, CommunityStoreState};
use crate::features::instances::{InstanceStoreGlobal, InstanceStoreState};
use crate::infra::i18n::AppLocale;

use super::open_project_detail;

fn init_test_stores(
    cx: &TestAppContext,
) -> (Entity<InstanceStoreState>, Entity<CommunityStoreState>) {
    cx.update(|cx| {
        let remote_cache = AppState::init_with_config(
            cx,
            AppLocale::ZhCn,
            AppConfig::with_default_minecraft_dir(PathBuf::from("test-mc")),
            None,
        );
        assert!(remote_cache.is_none());
        InstanceStoreGlobal::init(cx);
        CommunityStoreGlobal::init(cx);
        (
            InstanceStoreGlobal::entity(cx),
            CommunityStoreGlobal::entity(cx),
        )
    })
}

fn make_instance(id: &str, mc_version: &str, loader: LoaderSpec) -> InstanceRecord {
    InstanceRecord {
        manifest: InstanceManifest {
            id: id.to_owned(),
            name: format!("Instance {id}"),
            mc_version: mc_version.to_owned(),
            loader,
            icon_path: None,
            created_at: 0,
            last_played_at: None,
            play_time_secs: 0,
            overrides: InstanceConfig::default(),
        },
        instance_dir: PathBuf::from(format!("instances/{id}")),
    }
}

fn make_project(id: &str, title: &str) -> Arc<ProjectDetail> {
    Arc::new(ProjectDetail {
        id: id.to_owned(),
        slug: id.to_owned(),
        project_type: Some(ProjectType::Mod),
        title: title.to_owned(),
        description: format!("Description for {title}"),
        ..ProjectDetail::default()
    })
}

fn make_version(id: &str, mc: &str, loader: &str) -> ProjectVersion {
    ProjectVersion {
        id: id.to_owned(),
        game_versions: vec![mc.to_owned()],
        loaders: vec![loader.to_owned()],
        ..ProjectVersion::default()
    }
}

fn make_search_hit(id: &str, title: &str, description: &str) -> SearchHit {
    SearchHit {
        project_id: id.to_owned(),
        slug: id.to_owned(),
        project_type: Some(ProjectType::Mod),
        title: title.to_owned(),
        description: description.to_owned(),
        ..SearchHit::default()
    }
}

/// 通过搜索结果乐观首屏进入在途详情态，返回分配的详情代次与取消令牌。
fn enter_in_flight_detail(
    cx: &TestAppContext,
    community: &Entity<CommunityStoreState>,
    project_id: &str,
) -> (u64, CancellationToken) {
    cx.update(|cx| {
        community.update(cx, |s, _| {
            s.search.hits.push(make_search_hit(
                project_id,
                project_id,
                "Optimistic summary",
            ));
        });
        open_project_detail(cx, project_id.to_owned());
    });
    let (seq, cancel) = cx.read(|cx| {
        let s = community.read(cx);
        assert!(s.detail.loading);
        assert_eq!(
            s.detail.selected_project.as_ref().map(|p| p.id.as_str()),
            Some(project_id)
        );
        (s.detail.seq, s.detail.cancel.clone())
    });
    assert!(cancel.is_some());
    let token = cancel.unwrap_or_else(CancellationToken::new);
    assert!(!token.is_cancelled());
    (seq, token)
}

#[gpui_kit::test]
fn hover_hot_slot_path_a_backfills_l1_groups_for_active_instance_and_notifies(
    cx: &mut TestAppContext,
) {
    let (instances, community) = init_test_stores(cx);

    cx.update(|cx| {
        instances.update(cx, |s, cx| {
            s.instances = vec![
                make_instance(
                    "inst-fabric",
                    "1.21.4",
                    LoaderSpec::new(LoaderKind::Fabric, "0.16.10"),
                ),
                make_instance(
                    "inst-neoforge",
                    "1.20.1",
                    LoaderSpec::new(LoaderKind::NeoForge, "21.1.0"),
                ),
            ];
            s.select_instance("inst-neoforge", cx);
        });
    });

    let notified = Arc::new(AtomicUsize::new(0));
    let notified_observer = Arc::clone(&notified);
    let _sub = cx.update(|cx| {
        cx.observe(&community, move |_, _| {
            notified_observer.fetch_add(1, Ordering::SeqCst);
        })
    });

    let versions: Arc<[ProjectVersion]> = Arc::from(vec![
        make_version("v-214-fabric", "1.21.4", "fabric"),
        make_version("v-201-neoforge", "1.20.1", "neoforge"),
        make_version("v-201-fabric", "1.20.1", "fabric"),
    ]);
    let bundle = HoverHotBundle {
        detail: make_project("sodium", "Sodium"),
        versions,
        proj_validators: CacheValidators {
            etag: Some("\"proj-etag\"".to_owned()),
            last_modified: None,
        },
        vers_validators: CacheValidators {
            etag: Some("\"vers-etag\"".to_owned()),
            last_modified: None,
        },
    };
    cx.read(|cx| {
        let registry = &community.read(cx).prefetch.registry;
        registry.put_hover_hot_slot("sodium", bundle);
        assert!(registry.has_hover_hot_slot("sodium"));
    });

    cx.update(|cx| {
        open_project_detail(cx, "sodium".to_owned());
    });

    assert!(notified.load(Ordering::SeqCst) >= 1);

    cx.read(|cx| {
        let s = community.read(cx);
        // 悬停热槽应已被消费
        assert!(!s.prefetch.registry.has_hover_hot_slot("sodium"));

        // L1 内存热缓存应已回填项目详情与版本列表
        let l1_proj = s.prefetch.l1_cache.get_project("sodium", PROJECT_SOFT_TTL);
        assert!(l1_proj.is_fresh());
        if let CacheLookup::Fresh(entry) = l1_proj {
            assert_eq!(entry.value.title, "Sodium");
            assert_eq!(entry.validators.etag.as_deref(), Some("\"proj-etag\""));
        }
        let l1_vers = s
            .prefetch
            .l1_cache
            .get_versions("sodium", VERSIONS_SOFT_TTL);
        assert!(l1_vers.is_fresh());
        if let CacheLookup::Fresh(entry) = l1_vers {
            assert_eq!(entry.value.len(), 3);
            assert_eq!(entry.validators.etag.as_deref(), Some("\"vers-etag\""));
        }

        // 详情页状态已立即就绪并按活跃实例（1.20.1 / neoforge）置顶推荐并展开
        assert!(!s.detail.loading);
        assert!(s.detail.cancel.is_none());
        assert_eq!(
            s.detail.selected_project.as_ref().map(|p| p.id.as_str()),
            Some("sodium")
        );
        assert_eq!(s.detail.selected_versions.len(), 3);

        assert!(s.detail.cached_groups.is_some());
        if let Some(cached) = &s.detail.cached_groups {
            assert!(cached.matches(ProjectType::Mod, Some("1.20.1"), Some("neoforge")));
            assert_eq!(cached.groups.len(), 3);
            assert_eq!(cached.groups[0].key, "1.20.1::neoforge");
            assert!(cached.groups[0].recommended);
            assert!(!cached.groups[1].recommended);
        }
        assert_eq!(s.detail.expanded_version_groups.len(), 1);
        assert!(
            s.detail
                .expanded_version_groups
                .contains("1.20.1::neoforge")
        );
    });
}

#[gpui_kit::test]
fn l1_fresh_hit_path_b_renders_immediately_and_cache_miss_path_c_builds_optimistic_detail(
    cx: &mut TestAppContext,
) {
    let (instances, community) = init_test_stores(cx);

    cx.update(|cx| {
        instances.update(cx, |s, cx| {
            s.instances = vec![make_instance(
                "inst-fabric",
                "1.21.4",
                LoaderSpec::new(LoaderKind::Fabric, "0.16.10"),
            )];
            s.select_instance("inst-fabric", cx);
        });
    });

    // 路径 B：预填充新鲜的 L1 详情与版本列表，打开后直接渲染分组且无 loading
    let seq_before_b = cx.read(|cx| {
        let s = community.read(cx);
        s.prefetch.l1_cache.put_project(
            "lithium".to_owned(),
            make_project("lithium", "Lithium"),
            CacheValidators::default(),
        );
        s.prefetch.l1_cache.put_versions(
            "lithium".to_owned(),
            Arc::from(vec![
                make_version("v-211-neoforge", "1.21.1", "neoforge"),
                make_version("v-214-fabric", "1.21.4", "fabric"),
            ]),
            CacheValidators::default(),
        );
        s.detail.seq
    });

    cx.update(|cx| {
        open_project_detail(cx, "lithium".to_owned());
    });

    let seq_after_b = cx.read(|cx| {
        let s = community.read(cx);
        assert!(!s.detail.loading);
        assert!(s.detail.cancel.is_none());
        assert_eq!(s.detail.seq, seq_before_b + 1);
        assert_eq!(
            s.detail.selected_project.as_ref().map(|p| p.title.as_str()),
            Some("Lithium")
        );
        assert!(s.detail.cached_groups.is_some());
        if let Some(cached) = &s.detail.cached_groups {
            assert_eq!(cached.groups[0].key, "1.21.4::fabric");
            assert!(cached.groups[0].recommended);
        }
        assert!(s.detail.expanded_version_groups.contains("1.21.4::fabric"));
        s.detail.seq
    });

    // 路径 C：L1 未命中，从 search.hits 构造乐观首屏，进入 loading 并分配新代次与取消令牌
    cx.update(|cx| {
        community.update(cx, |s, _| {
            s.search.hits.push(make_search_hit(
                "iris",
                "Iris Shaders",
                "Modern shaders mod for Minecraft",
            ));
        });
        open_project_detail(cx, "iris".to_owned());
    });

    cx.read(|cx| {
        let s = community.read(cx);
        assert!(s.detail.loading);
        assert_eq!(s.detail.seq, seq_after_b + 1);
        assert!(s.detail.cancel.as_ref().is_some_and(|t| !t.is_cancelled()));
        assert!(s.detail.selected_versions.is_empty());
        assert!(s.detail.cached_groups.is_none());
        assert!(s.detail.selected_project.is_some());
        if let Some(proj) = &s.detail.selected_project {
            assert_eq!(proj.id, "iris");
            assert_eq!(proj.title, "Iris Shaders");
            assert_eq!(proj.description, "Modern shaders mod for Minecraft");
        }
    });
}

#[gpui_kit::test]
fn detail_seq_and_cancellation_converge_across_close_type_switch_preset_and_route_leave(
    cx: &mut TestAppContext,
) {
    let (_instances, community) = init_test_stores(cx);

    // 1. close_detail：取消旧令牌、递增代次并清空详情字段
    let (seq1, tok1) = enter_in_flight_detail(cx, &community, "proj-close");
    cx.update(|cx| {
        community.update(cx, CommunityStoreState::close_detail);
    });
    assert!(tok1.is_cancelled());
    cx.read(|cx| {
        let s = community.read(cx);
        assert_eq!(s.detail.seq, seq1 + 1);
        assert!(s.detail.cancel.is_none());
        assert!(!s.detail.loading);
        assert!(s.detail.selected_project.is_none());
    });

    // 2. set_project_type：切换类型取消在途详情、递增代次并清空搜索与详情态
    let (seq2, tok2) = enter_in_flight_detail(cx, &community, "proj-type");
    cx.update(|cx| {
        community.update(cx, |s, cx| s.set_project_type(ProjectType::Shader, cx));
    });
    assert!(tok2.is_cancelled());
    cx.read(|cx| {
        let s = community.read(cx);
        assert_eq!(s.detail.seq, seq2 + 1);
        assert_eq!(s.search.project_type, ProjectType::Shader);
        assert!(s.search.hits.is_empty());
        assert!(!s.detail.loading);
        assert!(s.detail.selected_project.is_none());
    });

    // 3. preset_for_instance：按目标实例预设筛选并取消在途详情、递增代次
    let (seq3, tok3) = enter_in_flight_detail(cx, &community, "proj-preset");
    cx.update(|cx| {
        community.update(cx, |s, cx| {
            s.preset_for_instance(
                ProjectType::Mod,
                "inst-preset".to_owned(),
                "1.21.4".to_owned(),
                Some("fabric".to_owned()),
                cx,
            );
        });
    });
    assert!(tok3.is_cancelled());
    cx.read(|cx| {
        let s = community.read(cx);
        assert_eq!(s.detail.seq, seq3 + 1);
        assert_eq!(s.install.target_instance_id.as_deref(), Some("inst-preset"));
        assert_eq!(s.search.game_version.as_deref(), Some("1.21.4"));
        assert_eq!(s.search.loader.as_deref(), Some("fabric"));
        assert!(!s.detail.loading);
        assert!(s.detail.selected_project.is_none());
    });

    // 4. trim_on_route_leave：离页裁剪取消在途详情、递增代次并清空热槽与 L1 缓存
    cx.read(|cx| {
        let s = community.read(cx);
        s.prefetch.registry.put_hover_hot_slot(
            "hot-leave",
            HoverHotBundle {
                detail: make_project("hot-leave", "Hot Leave"),
                versions: Arc::from(vec![make_version("v1", "1.21.4", "fabric")]),
                proj_validators: CacheValidators::default(),
                vers_validators: CacheValidators::default(),
            },
        );
        s.prefetch.l1_cache.put_project(
            "l1-leave".to_owned(),
            make_project("l1-leave", "L1 Leave"),
            CacheValidators::default(),
        );
    });
    let (seq4, tok4) = enter_in_flight_detail(cx, &community, "proj-leave");
    cx.update(|cx| {
        community.update(cx, CommunityStoreState::trim_on_route_leave);
    });
    assert!(tok4.is_cancelled());
    cx.read(|cx| {
        let s = community.read(cx);
        assert_eq!(s.detail.seq, seq4 + 1);
        assert!(s.detail.cancel.is_none());
        assert!(!s.detail.loading);
        assert!(s.detail.selected_project.is_none());
        assert!(!s.prefetch.registry.has_hover_hot_slot("hot-leave"));
        assert!(
            s.prefetch
                .l1_cache
                .get_project("l1-leave", PROJECT_SOFT_TTL)
                .is_miss()
        );
    });
}

#[gpui_kit::test]
fn select_target_instance_and_regroup_clears_stale_plan_and_reorders_groups(
    cx: &mut TestAppContext,
) {
    let (instances, community) = init_test_stores(cx);

    cx.update(|cx| {
        instances.update(cx, |s, cx| {
            s.instances = vec![
                make_instance(
                    "inst-fabric",
                    "1.21.4",
                    LoaderSpec::new(LoaderKind::Fabric, "0.16.10"),
                ),
                make_instance(
                    "inst-forge",
                    "1.20.1",
                    LoaderSpec::new(LoaderKind::Forge, "47.3.0"),
                ),
            ];
            s.select_instance("inst-fabric", cx);
        });
    });

    cx.read(|cx| {
        let s = community.read(cx);
        s.prefetch.l1_cache.put_project(
            "create".to_owned(),
            make_project("create", "Create"),
            CacheValidators::default(),
        );
        s.prefetch.l1_cache.put_versions(
            "create".to_owned(),
            Arc::from(vec![
                make_version("v-214-fabric", "1.21.4", "fabric"),
                make_version("v-201-forge", "1.20.1", "forge"),
                make_version("v-192-fabric", "1.19.2", "fabric"),
            ]),
            CacheValidators::default(),
        );
    });

    cx.update(|cx| {
        open_project_detail(cx, "create".to_owned());
    });

    // 模拟已选存档与已生成的依赖预检计划，随后切换目标实例至 1.20.1 / forge
    cx.update(|cx| {
        community.update(cx, |s, cx| {
            assert!(s.detail.expanded_version_groups.contains("1.21.4::fabric"));
            s.install.target_world_folder = Some("SurvivalWorld".to_owned());
            s.install.planned_version_id = Some("v-214-fabric".to_owned());
            s.install.dependency_plan = Some(Arc::new(DependencyPlan {
                root: make_version("v-214-fabric", "1.21.4", "fabric"),
                dependencies: Vec::new(),
                skipped_existing_projects: Vec::new(),
            }));

            s.select_target_instance_and_regroup(
                "inst-forge".to_owned(),
                ProjectType::Mod,
                "1.20.1",
                Some("forge"),
                cx,
            );
        });
    });

    cx.read(|cx| {
        let s = community.read(cx);
        assert_eq!(s.install.target_instance_id.as_deref(), Some("inst-forge"));
        assert!(s.install.target_world_folder.is_none());
        assert!(s.install.dependency_plan.is_none());
        assert!(s.install.planned_version_id.is_none());

        assert!(s.detail.cached_groups.is_some());
        if let Some(cached) = &s.detail.cached_groups {
            assert!(cached.matches(ProjectType::Mod, Some("1.20.1"), Some("forge")));
            assert_eq!(cached.groups.len(), 3);
            assert_eq!(cached.groups[0].key, "1.20.1::forge");
            assert!(cached.groups[0].recommended);
            assert!(!cached.groups[1].recommended);
            assert!(!cached.groups[2].recommended);
        }

        assert_eq!(s.detail.expanded_version_groups.len(), 1);
        assert!(s.detail.expanded_version_groups.contains("1.20.1::forge"));
        assert!(!s.detail.expanded_version_groups.contains("1.21.4::fabric"));
    });
}
