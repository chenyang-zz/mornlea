shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_always, fog_disabled;

uniform sampler2D terrain : filter_nearest, repeat_disable;
uniform vec4 terrain_rect = vec4(-1.0, -1.0, 1.0, 1.0);

void vertex() {
    vec2 uv = VERTEX.xy * 0.5 + 0.5;
    POSITION = vec4(mix(terrain_rect.xy, terrain_rect.zw, uv), 1.0, 1.0);
}

void fragment() {
    vec4 sample_value = texture(terrain, SCREEN_UV);
    if (sample_value.a <= 0.0) {
        discard;
    }
    ALBEDO = sample_value.rgb;
    DEPTH = sample_value.a;
}
