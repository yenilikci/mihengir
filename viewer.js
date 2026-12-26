// Draws one part from a GLB file of `mihengir export`, with WebGL 2 and nothing
// else. The file has the exact normal of the surface at every corner, so an
// edge between two faces is where the normals of two triangles differ.

const { sin, cos, hypot, max, min } = Math;
const TILT = 0.42;

const SURFACE = [
  `#version 300 es
  in vec3 position; in vec3 normal;
  uniform mat3 turn; uniform vec3 scale; uniform vec2 shift; uniform vec3 light; uniform float floorAt; uniform bool isShadow;
  out vec3 vNormal; out float vHeight;
  void main() {
    vec3 p = position;
    if (isShadow) p -= light * ((p.y - floorAt) / light.y);
    vNormal = turn * normal; vHeight = p.y;
    vec3 seen = turn * p;
    gl_Position = vec4(seen.xy * scale.xy + shift, -seen.z * scale.z + (isShadow ? 0.02 : 0.0), 1.0);
  }`,
  `#version 300 es
  precision highp float;
  in vec3 vNormal; in float vHeight;
  uniform vec3 color; uniform vec3 shadow; uniform vec3 scribe; uniform float mark; uniform float gloss; uniform bool isShadow; uniform float dots;
  out vec4 result;
  void main() {
    if (isShadow) { result = vec4(shadow, 1.0); return; }
    vec3 n = normalize(vNormal);
    float key = max(dot(n, normalize(vec3(-0.45, 0.62, 0.64))), 0.0);
    float fill = max(dot(n, normalize(vec3(0.8, 0.15, 0.5))), 0.0);
    float shine = pow(max(dot(n, normalize(vec3(-0.25, 0.36, 0.9))), 0.0), 40.0) * gloss;
    vec3 shaded = color * (0.36 + 0.62 * key + 0.16 * fill) + shine;
    float slope = fwidth(vHeight);
    float line = slope > 1e-5 ? 1.0 - smoothstep(0.7 * dots, 0.7 * dots + 1.0, abs(vHeight - mark) / slope) : 0.0;
    result = vec4(mix(shaded, scribe, line), 1.0);
  }`,
];
const EDGE = [
  `#version 300 es
  in vec3 from; in vec3 to; in vec2 corner;
  uniform mat3 turn; uniform vec3 scale; uniform vec2 shift; uniform vec2 pixel; uniform float wide;
  void main() {
    vec3 a = turn * from, b = turn * to;
    vec2 along = (b.xy - a.xy) * scale.xy / pixel;
    vec2 side = length(along) > 1e-6 ? normalize(vec2(-along.y, along.x)) : vec2(0.0);
    vec3 p = mix(a, b, corner.x);
    gl_Position = vec4(p.xy * scale.xy + shift + side * corner.y * wide * pixel, -p.z * scale.z - 0.004, 1.0);
  }`,
  `#version 300 es
  precision mediump float; uniform vec3 ink; out vec4 result;
  void main() { result = vec4(ink, 1.0); }`,
];

/** Positions in millimetres, normals and triangles of a binary glTF file. */
export function readGlb(buffer) {
  const view = new DataView(buffer);
  const jsonLength = view.getUint32(12, true);
  const json = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 20, jsonLength)));
  const start = 28 + jsonLength;
  const { attributes, indices } = json.meshes[0].primitives[0];
  const read = (index) => {
    const { bufferView, byteOffset = 0, componentType, count, type } = json.accessors[index];
    const at = start + (json.bufferViews[bufferView].byteOffset ?? 0) + byteOffset;
    const Kind = { 5123: Uint16Array, 5125: Uint32Array, 5126: Float32Array }[componentType];
    const length = count * (type === 'VEC3' ? 3 : 1);
    return new Kind(buffer.slice(at, at + length * Kind.BYTES_PER_ELEMENT));
  };
  return { positions: read(attributes.POSITION).map((x) => x * 1000), normals: read(attributes.NORMAL), triangles: read(indices) };
}

/** The lines where two faces meet: both ends have other normals on each side. */
function edgesOf({ positions, normals, triangles }) {
  const isSharp = (p, q) => [0, 1, 2].reduce((sum, axis) => sum + normals[p * 3 + axis] * normals[q * 3 + axis], 0) < 0.999;
  const names = new Map();
  const same = Array.from({ length: positions.length / 3 }, (_, vertex) => {
    // Where a round face closes, the two ends differ by a rounding error.
    const key = positions.subarray(vertex * 3, vertex * 3 + 3).map((x) => Math.round(x * 1e4)).join();
    if (!names.has(key)) names.set(key, vertex);
    return names.get(key);
  });
  const seen = new Map();
  const lines = [];
  for (let at = 0; at < triangles.length; at += 3) {
    for (let side = 0; side < 3; side += 1) {
      const [a, b] = [triangles[at + side], triangles[at + ((side + 1) % 3)]];
      const key = same[a] < same[b] ? `${same[a]} ${same[b]}` : `${same[b]} ${same[a]}`;
      const other = seen.get(key);
      if (!other) {
        seen.set(key, [a, b]);
        continue;
      }
      const [c, d] = same[other[0]] === same[a] ? other : [other[1], other[0]];
      if (isSharp(a, c) || isSharp(b, d)) {
        lines.push(...positions.subarray(a * 3, a * 3 + 3), ...positions.subarray(b * 3, b * 3 + 3));
      }
    }
  }
  return new Float32Array(lines);
}

export class Viewer {
  constructor(canvas, colors) {
    const gl = canvas.getContext('webgl2', { antialias: true, alpha: true, premultipliedAlpha: false });
    if (!gl) throw new Error('no WebGL 2');
    Object.assign(this, { canvas, gl, colors, yaw: -0.6, mark: 0, right: 0.5, count: 0 });
    this.surface = this.program(...SURFACE);
    this.edge = this.program(...EDGE);
    this.buffers = Object.fromEntries(['positions', 'normals', 'triangles', 'edges', 'corners'].map((name) => [name, gl.createBuffer()]));
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffers.corners);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, -0.5, 1, -0.5, 0, 0.5, 1, 0.5]), gl.STATIC_DRAW);
  }

  program(vertex, fragment) {
    const { gl } = this;
    const program = gl.createProgram();
    for (const [kind, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
      const shader = gl.createShader(kind);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
    const places = {};
    for (let index = 0; index < gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); index += 1) {
      const { name } = gl.getActiveUniform(program, index);
      places[name] = gl.getUniformLocation(program, name);
    }
    return { program, places, attribute: (name) => gl.getAttribLocation(program, name) };
  }

  /** Takes a part over. `color` and `gloss` come from its material. */
  load(mesh, { color, gloss }) {
    const { gl, buffers } = this;
    const { positions, normals, triangles } = mesh;
    const low = [Infinity, Infinity, Infinity];
    const high = [-Infinity, -Infinity, -Infinity];
    positions.forEach((value, at) => {
      low[at % 3] = min(low[at % 3], value);
      high[at % 3] = max(high[at % 3], value);
    });
    const middle = [(low[0] + high[0]) / 2, low[1], (low[2] + high[2]) / 2];
    // The part stands on the plate, and the plate is at height 0.
    const placed = positions.map((value, at) => value - middle[at % 3]);
    let around = 0;
    for (let at = 0; at < placed.length; at += 3) around = max(around, hypot(placed[at], placed[at + 2]));
    Object.assign(this, { color, gloss, around, height: high[1] - low[1], count: triangles.length, wide: triangles.BYTES_PER_ELEMENT === 4 });
    const edges = edgesOf({ positions: placed, normals, triangles });
    this.edgeCount = edges.length / 6;
    for (const [name, data] of [['positions', placed], ['normals', normals], ['edges', edges]]) {
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers[name]);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    }
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, buffers.triangles);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, triangles, gl.STATIC_DRAW);
  }

  /** CSS pixels for one millimetre, and where the plate is below the part. */
  frame({ width, height }, space) {
    const deep = 2 * this.around * sin(TILT);
    const zoom = min(space.width / (2 * this.around), space.height / (this.height * cos(TILT) + deep));
    const seen = (this.height * cos(TILT) + deep) * zoom;
    const x = space.left + space.width / 2;
    const y = space.top + space.height / 2 + seen / 2 - (deep / 2) * zoom;
    Object.assign(this, { zoom, x, y, size: { width, height } });
    return { x, y, zoom, rise: cos(TILT) * zoom };
  }

  draw() {
    const { gl, canvas, zoom, colors } = this;
    if (!this.count || !zoom) return;
    const density = min(devicePixelRatio || 1, 2);
    const [width, height] = [this.size.width * density, this.size.height * density].map(Math.round);
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    gl.viewport(0, 0, width, height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);

    const [s, c, u, v] = [sin(this.yaw), cos(this.yaw), sin(TILT), cos(TILT)];
    // By columns: what the axes of the part become on the screen.
    const turn = [c, -s * u, s * v, 0, v, u, -s, -c * u, c * v];
    const scale = [(2 * zoom) / this.size.width, (2 * zoom) / this.size.height, 0.9 / (hypot(this.around, this.height) * 3)];
    const shift = [(2 * this.x) / this.size.width - 1, 1 - (2 * this.y) / this.size.height];
    // The light stays with the viewer, so the shadow always falls to the right.
    const seen = [-0.55, 0.8, 0.15];
    const light = [c * seen[0] + s * seen[2], seen[1], c * seen[2] - s * seen[0]];

    const bind = ({ program, places, attribute }, name, buffer, size, stride = 0, offset = 0, divisor = 0) => {
      const at = attribute(name);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.buffers[buffer]);
      gl.enableVertexAttribArray(at);
      gl.vertexAttribPointer(at, size, gl.FLOAT, false, stride, offset);
      gl.vertexAttribDivisor(at, divisor);
    };
    const start = (one) => {
      for (let at = 0; at < 4; at += 1) gl.disableVertexAttribArray(at);
      gl.useProgram(one.program);
      gl.uniformMatrix3fv(one.places.turn, false, turn);
      gl.uniform3fv(one.places.scale, scale);
      gl.uniform2fv(one.places.shift, shift);
    };

    start(this.surface);
    bind(this.surface, 'position', 'positions', 3);
    bind(this.surface, 'normal', 'normals', 3);
    const { places } = this.surface;
    gl.uniform3fv(places.light, light);
    gl.uniform1f(places.floorAt, 0);
    gl.uniform3fv(places.color, this.color);
    gl.uniform3fv(places.shadow, colors.shadow);
    gl.uniform3fv(places.scribe, colors.scribe);
    gl.uniform1f(places.gloss, this.gloss);
    gl.uniform1f(places.mark, this.mark);
    gl.uniform1f(places.dots, density);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.buffers.triangles);
    const kind = this.wide ? gl.UNSIGNED_INT : gl.UNSIGNED_SHORT;
    for (const isShadow of [1, 0]) {
      gl.uniform1i(places.isShadow, isShadow);
      gl.drawElements(gl.TRIANGLES, this.count, kind, 0);
    }

    start(this.edge);
    gl.uniform2f(this.edge.places.pixel, 2 / width, 2 / height);
    gl.uniform1f(this.edge.places.wide, 1.4 * density);
    gl.uniform3fv(this.edge.places.ink, colors.ink);
    bind(this.edge, 'corner', 'corners', 2);
    bind(this.edge, 'from', 'edges', 3, 24, 0, 1);
    bind(this.edge, 'to', 'edges', 3, 24, 12, 1);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, this.edgeCount);
    for (const name of ['corner', 'from', 'to']) gl.vertexAttribDivisor(this.edge.attribute(name), 0);
  }
}
