const vertexSource = `#version 300 es
void main() {
  vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}`;

const fragmentSource = `#version 300 es
precision mediump float;
uniform vec2 uSize;
uniform float uTime;
out vec4 pixel;

void main() {
  vec2 point = (gl_FragCoord.xy - 0.5 * uSize) / uSize.y;
  pixel = vec4(0.0);
  for (int i = 0; i < 5; ++i) {
    float index = float(i);
    float wave = sin(uTime * 4.0 - index * 1.0);
    vec2 center = vec2((index - 2.0) * 0.41, wave * 0.14);
    float radius = 0.07 + 0.035 * (wave + 1.0);
    float distance = length(point - center);
    float fill = 1.0 - smoothstep(radius - 0.02, radius, distance);
    float edge = 1.0 - smoothstep(radius + 0.02, radius + 0.04, distance);
    float halo = (1.0 - smoothstep(radius, radius + 0.125, distance)) * 0.4;
    vec3 tint = mix(vec3(0.57, 0.94, 0.82), vec3(0.39, 0.62, 1.0), index / 4.0);
    vec4 dot = vec4(tint * halo, halo);
    dot = mix(dot, vec4(0.04, 0.10, 0.16, 1.0), edge);
    dot = mix(dot, vec4(tint, 1.0), fill);
    pixel = dot + pixel * (1.0 - dot.a);
  }
}`;

function createShader(canvas) {
  const gl = canvas.getContext('webgl2', { alpha: true, premultipliedAlpha: true });
  if (!gl) return null;
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, vertexSource], [gl.FRAGMENT_SHADER, fragmentSource]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }
  gl.useProgram(program);
  const size = gl.getUniformLocation(program, 'uSize');
  const time = gl.getUniformLocation(program, 'uTime');
  return seconds => {
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.uniform2f(size, canvas.width, canvas.height);
    gl.uniform1f(time, seconds);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
}

export function createLoadingIndicator(container) {
  const indicator = document.createElement('div');
  indicator.className = 'model-loading';
  indicator.setAttribute('role', 'status');
  indicator.setAttribute('aria-label', '正在加载模型');
  indicator.hidden = true;
  const canvas = document.createElement('canvas');
  canvas.hidden = true;
  canvas.setAttribute('aria-hidden', 'true');
  const dots = document.createElement('div');
  dots.className = 'model-loading-fallback';
  dots.hidden = true;
  dots.setAttribute('aria-hidden', 'true');
  for (let index = 0; index < 5; index++) {
    const dot = document.createElement('span');
    dot.style.animationDelay = `${index * -0.16}s`;
    dots.append(dot);
  }
  indicator.append(canvas, dots);
  container.append(indicator);

  const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
  let draw;
  let frame = 0;
  let started = 0;

  function paint(now) {
    frame = 0;
    if (!draw || indicator.hidden || document.hidden) return;
    const scale = Math.min(devicePixelRatio, 2);
    const width = Math.max(1, Math.round(canvas.clientWidth * scale));
    const height = Math.max(1, Math.round(canvas.clientHeight * scale));
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    draw(reducedMotion.matches ? 0 : ((now - started) / 1000) % (Math.PI * 2));
    if (!reducedMotion.matches) frame = requestAnimationFrame(paint);
  }

  function update() {
    cancelAnimationFrame(frame);
    frame = 0;
    if (draw && !indicator.hidden && !document.hidden) frame = requestAnimationFrame(paint);
  }

  canvas.addEventListener('webglcontextlost', () => {
    draw = null;
    canvas.hidden = true;
    dots.hidden = false;
    update();
  });
  document.addEventListener('visibilitychange', update);
  reducedMotion.addEventListener('change', update);
  window.addEventListener('resize', () => {
    if (reducedMotion.matches) update();
  });

  return (loading, label) => {
    if (label) indicator.setAttribute('aria-label', label);
    if (indicator.hidden === !loading) return;
    indicator.hidden = !loading;
    if (loading && draw === undefined) {
      draw = createShader(canvas);
      canvas.hidden = !draw;
      dots.hidden = Boolean(draw);
    }
    if (loading) started = performance.now();
    update();
  };
}
