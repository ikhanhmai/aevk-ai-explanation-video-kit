// One triangle that covers the whole target; the fragment shaders use gl_FragCoord.
in vec3 position;
void main() {
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
