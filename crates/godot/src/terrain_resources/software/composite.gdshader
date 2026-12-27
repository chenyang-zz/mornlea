shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_always, fog_disabled;

uniform sampler2D terrain : filter_nearest, repeat_disable;

void vertex() {
    POSITION = vec4(VERTEX.xy, 1.0, 1.0);
}

void fragment() {
    vec4 sample_value = texture(terrain, SCREEN_UV);
    if (sample_value.a <= 0.0) {
        discard;
    }
    ALBEDO = sample_value.rgb;
    DEPTH = sample_value.a;
}
