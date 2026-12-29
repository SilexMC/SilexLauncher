//! 动画播放器姿态有限性与洗牌袋调度单元测试。

use super::AnimPlayer;
use super::sub_idle::IdleAnimation;
use crate::model::BoneId;

#[test]
fn all_idle_animations_and_interact_produce_finite_poses() {
    let mut anim = AnimPlayer::new(42);
    for kind in IdleAnimation::ALL {
        anim.play_sub_idle(kind);
        assert_eq!(anim.active_sub_idle(), Some(kind));
        let steps = ((kind.duration() / 0.05).ceil() as usize) + 4;
        for _ in 0..steps {
            let pose = anim.advance(0.05);
            for bone in [
                BoneId::Head,
                BoneId::Body,
                BoneId::RightArm,
                BoneId::LeftArm,
                BoneId::RightLeg,
                BoneId::LeftLeg,
                BoneId::Cape,
            ] {
                assert!(pose.matrix_for(bone).is_finite());
            }
        }
        assert_eq!(anim.active_sub_idle(), None);
    }

    // 验证点击互动轻跳防连点鬼畜（播放中与冷却期内忽略重复触发）
    assert!(anim.trigger_interact());
    assert!(!anim.trigger_interact());
    for _ in 0..20 {
        let pose = anim.advance(0.04);
        assert!(pose.body.is_finite());
        assert!(pose.right_leg.is_finite());
        assert!(pose.cape.is_finite());
    }
    // 冷却结束后允许再次触发
    assert!(anim.trigger_interact());
}

#[test]
fn shuffle_bag_cycles_all_idle_animations_without_immediate_repeat() {
    let mut anim = AnimPlayer::new(2026);
    let mut seen = Vec::new();
    let mut prev: Option<IdleAnimation> = None;

    for _ in 0..2400 {
        let _ = anim.advance(0.05);
        let cur = anim.active_sub_idle();
        if cur != prev {
            if let Some(kind) = cur {
                if let Some(&last_seen) = seen.last() {
                    assert_ne!(
                        last_seen, kind,
                        "consecutive idle animations must not repeat"
                    );
                }
                seen.push(kind);
            }
            prev = cur;
        }
    }

    assert!(
        seen.len() >= IdleAnimation::ALL.len(),
        "expected full cycle of idle animations, got {}",
        seen.len()
    );
    for kind in IdleAnimation::ALL {
        assert!(
            seen.contains(&kind),
            "shuffle bag should play every idle animation ({kind:?})"
        );
    }
}
