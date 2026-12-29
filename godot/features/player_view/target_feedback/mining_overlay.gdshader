shader_type spatial;
render_mode unshaded, depth_draw_never, cull_back;

uniform sampler2DArray atlas : filter_nearest, repeat_disable;
uniform sampler2D terrain_depth : hint_default_black, filter_nearest, repeat_disable;
uniform sampler2D terrain_water : hint_default_transparent, filter_nearest, repeat_disable;
uniform bool use_terrain_depth = false;
uniform int stage : hint_range(0, 9);
varying vec2 face_uv;

void vertex() {
	vec3 local = VERTEX / 1.004;
	if (abs(NORMAL.y) > 0.5) {
		face_uv = local.zx;
	} else {
		face_uv = vec2(abs(NORMAL.x) > 0.5 ? local.z : local.x, -local.y);
	}
	face_uv += vec2(0.5);
}

void fragment() {
	float wd = 0.0;
	float fd = 0.0;
	if (use_terrain_depth) {
		vec4 enc = texture(terrain_depth, SCREEN_UV);
		float td = (enc.r * 255.0 * 256.0 + enc.g * 255.0) / 65535.0;
		wd = (enc.b * 255.0 * 256.0 + enc.a * 255.0) / 65535.0;
		fd = (td > 0.0 || wd > 0.0) ? sqrt(sqrt(clamp(FRAGCOORD.z, 0.0, 1.0))) : 0.0;
		if (td > 0.0 && fd + 0.0006 < td) {
			discard;
		}
	}
	vec4 texel = texture(atlas, vec3(face_uv, float(69 + stage)));
	if (texel.a < 0.5) {
		discard;
	}
	vec3 rgb = pow(texel.rgb, vec3(2.2));
	if (use_terrain_depth && wd > 0.0 && fd + 0.00005 < wd) {
		vec4 water = texture(terrain_water, SCREEN_UV);
		rgb = mix(rgb, water.rgb, water.a);
	}
	ALBEDO = rgb;
	ALPHA = 1.0;
}
