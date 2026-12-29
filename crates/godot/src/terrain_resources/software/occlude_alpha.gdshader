shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, fog_disabled;

uniform vec4 albedo_color = vec4(1.0);
uniform bool use_vertex_color = false;
uniform sampler2D terrain_depth : hint_default_black, filter_nearest, repeat_disable;
uniform float depth_bias = 0.0006;

void fragment() {
	vec2 enc = texture(terrain_depth, SCREEN_UV).rg;
	float td = (enc.r * 255.0 * 256.0 + enc.g * 255.0) / 65535.0;
	if (td > 0.0) {
		float fd = sqrt(sqrt(clamp(FRAGCOORD.z, 0.0, 1.0)));
		if (fd + depth_bias < td) {
			discard;
		}
	}
	vec4 base = use_vertex_color ? COLOR * albedo_color : albedo_color;
	ALBEDO = base.rgb;
	ALPHA = base.a;
}
