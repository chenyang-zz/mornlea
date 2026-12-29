shader_type spatial;
render_mode unshaded, cull_disabled, fog_disabled;

uniform sampler2D albedo_tex : filter_nearest, repeat_disable;
uniform vec2 uv_scale = vec2(1.0, 1.0);
uniform vec2 uv_offset = vec2(0.0, 0.0);
uniform sampler2D terrain_depth : hint_default_black, filter_nearest, repeat_disable;
uniform float depth_bias = 0.00025;

void fragment() {
	vec2 enc = texture(terrain_depth, SCREEN_UV).rg;
	float td = (enc.r * 255.0 * 256.0 + enc.g * 255.0) / 65535.0;
	if (td > 0.0) {
		float fd = sqrt(sqrt(clamp(FRAGCOORD.z, 0.0, 1.0)));
		if (fd + depth_bias < td) {
			discard;
		}
	}
	vec4 texel = texture(albedo_tex, UV * uv_scale + uv_offset);
	if (texel.a < 0.5) {
		discard;
	}
	ALBEDO = texel.rgb;
}
