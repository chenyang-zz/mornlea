shader_type spatial;
render_mode unshaded, cull_disabled, fog_disabled;

uniform sampler2D albedo_tex : filter_nearest, repeat_disable;
uniform vec2 uv_scale = vec2(1.0, 1.0);
uniform vec2 uv_offset = vec2(0.0, 0.0);
uniform sampler2D terrain_depth : hint_default_black, filter_nearest, repeat_disable;
uniform sampler2D terrain_water : hint_default_transparent, filter_nearest, repeat_disable;
uniform float depth_bias = 0.00025;
uniform vec3 fog_color = vec3(0.68, 0.82, 0.96);
uniform float fog_density = 0.0;
uniform bool enclosed_fog = false;

void fragment() {
	vec4 enc = texture(terrain_depth, SCREEN_UV);
	float td = (enc.r * 255.0 * 256.0 + enc.g * 255.0) / 65535.0;
	float wd = (enc.b * 255.0 * 256.0 + enc.a * 255.0) / 65535.0;
	float fd = (td > 0.0 || wd > 0.0) ? sqrt(sqrt(clamp(FRAGCOORD.z, 0.0, 1.0))) : 0.0;
	if (td > 0.0 && fd + depth_bias < td) {
		discard;
	}
	vec4 texel = texture(albedo_tex, UV * uv_scale + uv_offset);
	if (texel.a < 0.5) {
		discard;
	}
	vec3 rgb = texel.rgb;
	if (enclosed_fog || fog_density > 0.0) {
		float dist = max(-VERTEX.z, 0.0);
		float factor = enclosed_fog ? clamp(1.0 - dist / 48.0, 0.0, 1.0) : exp(-dist * fog_density);
		rgb = mix(fog_color, rgb, factor);
	}
	if (wd > 0.0 && fd + 0.00005 < wd) {
		vec4 water = texture(terrain_water, SCREEN_UV);
		rgb = mix(rgb, water.rgb, water.a);
	}
	ALBEDO = rgb;
}
