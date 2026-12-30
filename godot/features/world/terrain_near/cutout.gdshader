shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_always;

#include "res://features/world/terrain_near/shading.gdshaderinc"

uniform sampler2DArray atlas : filter_nearest_mipmap, repeat_enable;

uniform float daylight : hint_range(0.0, 1.0) = 1.0;
uniform float sky_light_floor : hint_range(0.0, 1.0) = 0.0;

varying vec4 terrain_data;

void vertex() {
	terrain_data = CUSTOM0;
}

void fragment() {
	vec4 texel = texture(atlas, vec3(UV, terrain_data.w));
	if (texel.a < 0.5) {
		discard;
	}
	ALBEDO = terrain_near_shade(texel.rgb, terrain_data, daylight, sky_light_floor);
}
