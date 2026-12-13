shader_type canvas_item;
render_mode unshaded;

uniform sampler2D scene : hint_screen_texture, filter_nearest, repeat_disable;
uniform sampler2D custom_mask : filter_nearest, repeat_disable;
uniform bool custom = false;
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
        if (custom) {
            ink = texture(custom_mask, (a + vec2(0.5)) / 15.0).a;
        } else if (a.x == 7.0 || a.y == 7.0) {
            ink = 1.0;
        }
    }
    vec2 d = p - vec2(0.0, 17.0);
    if (d.y >= 0.0) {
        if (ready_mark) {
            // A full-strength hit is available against the current target.
            float line = abs(d.x - 5.0);
            if (d.x >= 1.0 && d.x <= 14.0 && abs(d.y - (11.0 - line)) < 1.5) {
                ink = 1.0;
            }
        } else if (progress >= 0 && d.y < 4.0) {
            ink = (d.x < float(progress)) ? 1.0 : 0.28;
        }
    }
    vec3 background = textureLod(scene, SCREEN_UV, 0.0).rgb;
    COLOR = vec4(vec3(1.0) - background, ink);
}
