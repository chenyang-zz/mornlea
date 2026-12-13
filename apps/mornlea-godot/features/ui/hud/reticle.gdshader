shader_type canvas_item;
render_mode unshaded;

uniform sampler2D scene : hint_screen_texture, filter_nearest, repeat_disable;
uniform sampler2D crosshair : filter_nearest, repeat_disable;
uniform sampler2D crosshair_attack_indicator_full : filter_nearest, repeat_disable;
uniform sampler2D crosshair_attack_indicator_background : filter_nearest, repeat_disable;
uniform sampler2D crosshair_attack_indicator_progress : filter_nearest, repeat_disable;
uniform vec2 center_offset;
uniform int progress = -1;
uniform bool ready_mark = false;

void fragment() {
    // All coordinates are integer GUI pixels. The BackBufferCopy is restricted
    // to the reticle, including space for the optional indicator below it.
    vec2 p = floor(UV * vec2(16.0, 33.0));
    vec2 a = p - center_offset;
    float ink = 0.0;
    if (all(greaterThanEqual(a, vec2(0.0))) && all(lessThan(a, vec2(15.0)))) {
        ink = texture(crosshair, (a + vec2(0.5)) / 15.0).a;
    }
    vec2 d = p - vec2(0.0, 17.0);
    if (d.y >= 0.0) {
        if (ready_mark) {
            ink = texture(crosshair_attack_indicator_full, (d + vec2(0.5)) / 16.0).a;
        } else if (progress >= 0 && d.y < 4.0) {
            vec2 uv = (d + vec2(0.5)) / vec2(16.0, 4.0);
            ink = texture(crosshair_attack_indicator_background, uv).a;
            if (d.x < float(progress)) {
                ink = max(ink, texture(crosshair_attack_indicator_progress, uv).a);
            }
        }
    }
    vec3 background = textureLod(scene, SCREEN_UV, 0.0).rgb;
    COLOR = vec4(vec3(1.0) - background, ink);
}
