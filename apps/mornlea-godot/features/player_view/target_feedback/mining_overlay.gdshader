shader_type spatial;
render_mode unshaded, depth_draw_never, cull_back;

uniform sampler2DArray atlas : filter_nearest, repeat_disable;
uniform int stage : hint_range(0, 9);
varying vec2 face_uv;

void vertex() {
	vec3 local = VERTEX / 1.002;
	if (abs(NORMAL.y) > 0.5) {
		face_uv = local.zx;
	} else {
		face_uv = vec2(abs(NORMAL.x) > 0.5 ? local.z : local.x, -local.y);
	}
	face_uv += vec2(0.5);
}

void fragment() {
	vec4 texel = texture(atlas, vec3(face_uv, float(69 + stage)));
	if (texel.a < 0.5) {
		discard;
	}
	ALBEDO = pow(texel.rgb, vec3(2.2));
	ALPHA = 1.0;
}
