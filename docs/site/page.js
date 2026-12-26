import { Viewer, readGlb } from './viewer.js';

const { abs, max, min, round } = Math;
const $ = (id) => document.getElementById(id);
const parts = await (await fetch('parts/index.json')).json();

/** How the materials of the scripts look: a color and how much they shine. */
const LOOKS = {
  aluminium_6061: { color: [0.86, 0.88, 0.87], gloss: 0.25 },
  stainless_steel_304: { color: [0.72, 0.77, 0.8], gloss: 0.4 },
  abs: { color: [0.95, 0.77, 0.3], gloss: 0.08 },
};
const STEEL = { color: [0.66, 0.68, 0.68], gloss: 0.35 };

const calm = matchMedia('(prefers-reduced-motion: reduce)');
const view = $('view');
const gauge = $('gauge');
const meshes = new Map();
let viewer = null;
try {
  viewer = new Viewer($('part'), { ink: [0.11, 0.14, 0.13], shadow: [0.263, 0.33, 0.247], scribe: [1, 0.416, 0.169] });
} catch {
  // Without WebGL 2, the reports still work.
  view.hidden = true;
  $('mark').closest('label').hidden = true;
}

let part = parts[0];
let build = part.builds[0];

const element = (name, content, className) => {
  const made = document.createElement(name);
  made.textContent = content;
  if (className) made.className = className;
  return made;
};
const settingOf = ({ facts }) => facts.params.find(({ name }) => name === part.param);
const label = ({ value, unit }) => (unit ? `${value} ${unit}` : `${value}`);

/* The part and what the engine says about it */

function describe() {
  const [solid] = build.facts.parts;
  const setting = settingOf(build);
  const command = `${part.file} --param ${part.param}=${setting.value}${setting.unit ?? ''}`;
  $('param').textContent = part.param[0].toUpperCase() + part.param.slice(1);
  $('value-text').textContent = label(setting);
  $('file').textContent = part.file;
  $('command').textContent = `mihengir build ${command}`;
  const { checks } = build.facts;
  const facts = {
    Size: `${solid.bbox_mm.size.map((side) => +side.toFixed(2)).join(' × ')} mm`,
    Volume: `${(solid.volume_mm3 / 1000).toPrecision(6)} cm³`,
    Mass: solid.mass_g ? `${solid.mass_g.toPrecision(3)} g` : 'no material',
    Checks: `${checks.passed} of ${checks.passed + checks.failed + checks.undecided} pass`,
  };
  $('facts').replaceChildren(...Object.entries(facts).flatMap(([name, value]) => [element('dt', name), element('dd', value)]));
  $('report').replaceChildren(...build.report.trimEnd().split('\n').flatMap((line) => {
    const isSetting = line.startsWith(`param ${part.param} `);
    return [element('span', line, isSetting ? 'now' : line.startsWith('checks') ? 'check' : ''), '\n'];
  }));
}

function showSource() {
  $('source').replaceChildren(...part.source.trimEnd().split('\n').flatMap((line) => {
    const isParam = line.includes(`param("${part.param}"`);
    const kind = isParam ? 'now' : line.startsWith('#') ? 'note' : /^\s*expect\(/.test(line) ? 'check' : '';
    return [element('span', line, kind), '\n'];
  }));
}

async function put() {
  describe();
  if (!viewer) return;
  const wanted = build;
  if (!meshes.has(wanted.mesh)) {
    meshes.set(wanted.mesh, fetch(`parts/${wanted.mesh}`).then((file) => file.arrayBuffer()).then(readGlb));
  }
  const mesh = await meshes.get(wanted.mesh);
  if (wanted !== build) return;
  viewer.load(mesh, LOOKS[wanted.facts.parts[0].material] ?? STEEL);
  draw();
}

/* The gauge beside the part has the scale of the part. */

const SVG = 'http://www.w3.org/2000/svg';
const shape = (name, attributes, content = '') => {
  const made = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) made.setAttribute(key, value);
  made.textContent = content;
  return made;
};
let frame = null;

function draw() {
  if (!viewer?.count) return;
  const size = { width: view.clientWidth, height: view.clientHeight };
  const isWide = innerWidth > 896;
  const beam = size.width - (isWide ? max(96, size.width * 0.045 + 56) : 72);
  const space = isWide
    ? { left: size.width * 0.5, width: beam - size.width * 0.5 - 70, top: 110, height: size.height - 170 }
    : { left: 16, width: beam - 60, top: 24, height: size.height - 64 };
  frame = viewer.frame(size, space);
  viewer.mark = (viewer.height * $('mark').value) / 1000;
  viewer.draw();

  const at = (height) => round((frame.y - height * frame.rise) * 2) / 2;
  const step = [0.5, 1, 2, 5, 10].find((mm) => mm * frame.rise >= 4.5) ?? 20;
  const top = isWide ? 84 : 12;
  let ticks = `M${beam} ${top}V${at(0)}`;
  const numbers = [];
  for (let index = 0; at(index * step) >= top; index += 1) {
    const y = at(index * step);
    ticks += `M${beam} ${y}h${index % 10 === 0 ? -20 : index % 5 === 0 ? -14 : -8}`;
    if (index % 10 === 0 && abs(y - at(viewer.mark)) > 18) numbers.push(shape('text', { x: beam + 10, y: y + 4 }, index * step));
  }
  const y = at(viewer.mark);
  const tip = frame.x + viewer.around * frame.zoom + 10;
  const drawing = shape('svg', {});
  drawing.append(
    shape('path', { class: 'ticks', d: ticks }),
    ...numbers,
    shape('path', { class: 'arm', d: `M${tip + 14} ${y}H${beam}` }),
    shape('path', { class: 'tip', d: `M${tip} ${y}l18 -5v10zM${beam - 4} ${y - 13}h${size.width - beam + 4}v26h${beam - 4 - size.width}z` }),
    shape('text', { class: 'value', x: beam + 6, y: y + 4.5 }, viewer.mark.toFixed(1)),
    shape('rect', { class: 'grip', x: tip, y: y - 22, width: size.width - tip, height: 44 }),
  );
  gauge.replaceChildren(drawing);
  $('mark-text').textContent = `${viewer.mark.toFixed(1)} mm`;
}

/* What the visitor can do */

function choose(next) {
  part = next;
  const start = part.builds.findIndex((one) => settingOf(one).value === settingOf(one).default);
  build = part.builds[max(0, start)];
  $('value').max = part.builds.length - 1;
  $('value').value = max(0, start);
  showSource();
  return put();
}

$('parts').append(...parts.map((one, index) => {
  const choice = document.createElement('label');
  const input = Object.assign(document.createElement('input'), { type: 'radio', name: 'part', checked: index === 0 });
  input.addEventListener('change', () => choose(one));
  choice.append(input, element('span', one.title));
  return choice;
}));
$('value').addEventListener('input', ({ target }) => {
  build = part.builds[target.value];
  put();
});
$('mark').addEventListener('input', draw);

const drag = (target, move) => {
  target.addEventListener('pointerdown', (event) => {
    if (target === gauge && !event.target.closest('.grip')) return;
    stop();
    target.setPointerCapture(event.pointerId);
    let last = event;
    const onMove = (next) => { move(next.clientX - last.clientX, next.clientY - last.clientY); last = next; };
    target.addEventListener('pointermove', onMove);
    for (const end of ['pointerup', 'pointercancel']) {
      target.addEventListener(end, () => target.removeEventListener('pointermove', onMove), { once: true });
    }
  });
};
const turn = (by) => { viewer.yaw += by; draw(); };
if (viewer) {
  drag($('part'), (x) => turn(-x * 0.01));
  drag(gauge, (_, y) => {
    const mark = viewer.mark - y / frame.rise;
    $('mark').value = (1000 * min(viewer.height, max(0, mark))) / viewer.height;
    draw();
  });
  $('part').addEventListener('keydown', ({ key }) => {
    if (key === 'ArrowLeft') turn(0.12);
    if (key === 'ArrowRight') turn(-0.12);
  });
  new ResizeObserver(draw).observe(view);
}

/* Once, when the page opens: the part turns into place while the line comes down. */

let opening = 0;
function stop() {
  cancelAnimationFrame(opening);
}
function open() {
  const [yaw, mark, begin] = [viewer.yaw, Number($('mark').value), performance.now()];
  const next = (now) => {
    const left = (1 - min(1, max(0, now - begin) / 1600)) ** 3;
    viewer.yaw = yaw - 1.1 * left;
    $('mark').value = mark + (1000 - mark) * left;
    draw();
    if (left) opening = requestAnimationFrame(next);
  };
  opening = requestAnimationFrame(next);
}
$('panel').addEventListener('pointerdown', stop);
await choose(part);
if (viewer && !calm.matches) open();

for (const copy of document.querySelectorAll('[data-copy]')) {
  copy.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(copy.dataset.copy);
      copy.textContent = 'Copied';
    } catch {
      copy.textContent = 'Select it';
      getSelection().selectAllChildren(copy.previousElementSibling);
    }
    setTimeout(() => { copy.textContent = 'Copy'; }, 2000);
  });
}
