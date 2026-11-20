use nsh_core::prelude::*;

pub const INSTANT_MS: f32 = 120.0;
pub const FAST_MS: f32 = 180.0;
pub const BASE_MS: f32 = 240.0;
pub const PRESS_SCALE: f32 = 0.97;

pub fn enter_fade_up() -> Motion {
    let spec = MotionSpec::new(KeyframeTiming::new(BASE_MS))
        .values(MotionChannel::Opacity, [0.0, 1.0])
        .track(
            MotionChannel::TranslateY,
            [
                Keyframe::at(0.0, 8.0).ease(Easing::EaseOut),
                Keyframe::at(1.0, 0.0),
            ],
        );
    motion().entering(spec)
}

pub fn enter_fade_down() -> Motion {
    let spec = MotionSpec::new(KeyframeTiming::new(BASE_MS))
        .values(MotionChannel::Opacity, [0.0, 1.0])
        .track(
            MotionChannel::TranslateY,
            [
                Keyframe::at(0.0, -8.0).ease(Easing::EaseOut),
                Keyframe::at(1.0, 0.0),
            ],
        );
    motion().entering(spec)
}
