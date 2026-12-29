shader_type spatial;
render_mode unshaded, depth_draw_never, cull_back, fog_disabled;

uniform sampler2DArray atlas : filter_nearest, repeat_disable;
uniform sampler2D terrain_depth : hint_default_black, filter_nearest, repeat_disable;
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
	if (use_terrain_depth) {
		vec2 enc = texture(terrain_depth, SCREEN_UV).rg;
		float td = (enc.r * 255.0 * 256.0 + enc.g * 255.0) / 65535.0;
		if (td > 0.0) {
			float fd = sqrt(sqrt(clamp(FRAGCOORD.z, 0.0, 1.0)));
			if (fd + 0.0006 < td) {
				discard;
			}
		}
	}
	vec4 texel = texture(atlas, vec3(face_uv, float(69 + stage)));
	if (texel.a < 0.5) {
		discard;
	}
	ALBEDO = pow(texel.rgb, vec3(2.2));
	ALPHA = 1.0;
}
