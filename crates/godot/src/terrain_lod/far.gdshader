shader_type spatial;
render_mode unshaded, cull_back, depth_draw_always;

uniform float daylight : hint_range(0.0, 1.0) = 1.0;

void fragment() {
	float level = clamp(daylight, 0.0, 1.0);
	float gate = clamp((level - 0.15) / 0.35, 0.0, 1.0);
	float day_t = gate * gate * (3.0 - 2.0 * gate);
	float night_amb = mix(0.3, 1.0, day_t);
	float night_expo = mix(0.5, 1.0, day_t);
	float base = level * night_amb * night_expo;
	vec3 linear = pow(COLOR.rgb, vec3(2.2)) * (COLOR.a * base);
	ALBEDO = clamp(
		(linear * (2.51 * linear + 0.03)) / (linear * (2.43 * linear + 0.59) + 0.14),
		vec3(0.0),
		vec3(1.0)
	);
}
