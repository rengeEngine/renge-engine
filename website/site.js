{
const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
const root = document.documentElement;
const make = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const label = key => { const s = key.replaceAll('-', ' '); return s[0].toUpperCase() + s.slice(1); };

// What the Inspector says about each section. true and false are drawn as check boxes.
const PROPS = {
  top: ['Renge Engine', 'Fly down the page to see what is in it', {
    Engine: { Version: '0.21.0', License: 'GPL-3.0-only', 'Written in': 'Rust', Scripts: 'Luau' },
    'Runs on': { macOS: true, Windows: true, Linux: true },
    Needs: { Account: false, 'Our servers': false } }],
  renderer: ['Renderer', 'Drag across the room to compare versions', {
    Lighting: { BouncedLight: 'Every preset', RayTracingCard: 'Not needed', SunShadows: true },
    Picture: { Upscaling: 'FSR 3.1', MotionBlur: true, CustomShaders: true },
    Presets: { Count: '4', Names: 'Low to Ultra' } }],
  materials: ['Materials', 'Click a material to look at it closely', {
    Library: { BuiltIn: '75', License: 'CC0' },
    Maps: { Normal: true, Roughness: true, Height: true },
    'Your own': { Materials: true, StoredWithPlace: true } }],
  editor: ['Editor', 'Pick a color scheme to recolor the page', {
    Layout: { SideStrip: true, FloatingTools: true, DockAnywhere: true, PopOutPanels: true },
    Tools: { Terrain: true, Materials: true, Animation: true, EditTogether: 'Over Steam' } }],
  movement: ['DefaultPlayer.Character', 'Hold Space to keep hopping', {
    Movement: { Movement: 'Source', Acceleration: '10', Friction: '5', StopSpeed: '0.4', AirAcceleration: '12', AirSpeed: '0.15', MaxSpeed: '2.5', SurfAngle: '45.6', AutoHop: true } }],
  scripting: ['Scripting', 'Switch tabs for more examples', {
    Language: { Name: 'Luau', Types: true, Classes: 'Experimental' },
    'Write in': { BuiltInEditor: true, Neovim: true } }],
  sharing: ['Steam and export', 'Friends join from Steam', {
    Multiplayer: { Through: 'Steam', MaxPlayers: '8', TextChat: true, VoiceChat: true, PlayerSaves: true },
    Export: { macOS: true, Windows: true, Linux: true } }],
  build: ['Build it', 'Copy the commands into a terminal', {
    Needs: { Rust: true, Account: false },
    'Tried on': { macOS: true, 'Windows, 0.21': false, 'Linux, 0.21': false } }],
  docs: ['Docs', 'The guides open on GitHub', { Docs: { Format: 'Markdown', InTheEditor: 'Help > Docs' } }],
  about: ['Credits', 'Thank you for reading', { License: { Code: 'GPL-3.0-only', Materials: 'CC0', PlayerModel: 'CC0', Icons: 'MIT' } }],
};
function propList(groups) {
  const out = [];
  for (const g in groups) {
    const dl = make('dl', { className: 'props' });
    for (const [k, v] of Object.entries(groups[g])) {
      const dd = make('dd');
      if (typeof v === 'boolean') {
        const box = make('span', { className: 'box' + (v ? ' on' : '') });
        box.setAttribute('role', 'img'); box.setAttribute('aria-label', v ? 'Yes' : 'No');
        if (v) box.append(make('i', { className: 'i-check' }));
        dd.append(box);
      } else dd.append(v);
      dl.append(make('dt', { textContent: k }), dd);
    }
    out.push(make('div', { className: 'group', textContent: g }), dl);
  }
  return out;
}
for (const el of $$('.inline-props')) el.append(...propList(PROPS[el.dataset.for][2]));

// Color schemes
const select = make('select', { id: 'scheme' });
select.setAttribute('aria-label', 'Color scheme');
for (const s of SCHEMES) {
  select.append(make('option', { value: s.id, textContent: s.name }));
  const b = make('button', { type: 'button' }), strip = make('div');
  b.dataset.id = s.id;
  for (const [v, c] of [['g', 'bg'], ['p', 'panel'], ['b', 'divider'], ['f', 'text']]) b.style.setProperty('--' + v, s.c[c]);
  for (const c of ['accent', 'info', 'success', 'warn', 'error']) { const u = make('u'); u.style.background = s.c[c]; strip.append(u); }
  b.append(strip, make('span', { textContent: s.name }));
  b.onclick = () => setScheme(s.id);
  $('#schemegrid').append(b);
}
function setScheme(id) {
  const s = applyScheme(id);
  keep('scheme', s.id);
  showScheme(s.id);
}
function showScheme(id) {
  select.value = id;
  for (const b of $$('#schemegrid button')) b.setAttribute('aria-pressed', b.dataset.id === id);
}
select.onchange = () => setScheme(select.value);
showScheme(root.dataset.scheme);
const schemeRow = make('dl', { className: 'props' }, make('dt', { textContent: 'ColorScheme' }), make('dd', {}, select));
const schemeGroup = make('div', { className: 'group', textContent: 'This page' });

// Which section is in view: selected in the Scene, shown in the Inspector and the status bar
const sections = Object.keys(PROPS).map(id => document.getElementById(id));
let current;
function follow() {
  const line = innerHeight * .4;
  let at = sections[0];
  for (const s of sections) if (s.getBoundingClientRect().top < line) at = s;
  if (scrollY + innerHeight >= root.scrollHeight - 4) at = sections.at(-1);
  $('#s-cam').textContent = `Camera 0, ${-Math.round(scrollY / 10) || 0}, 0`;
  if (at === current) return;
  current = at;
  const [name, hint, groups] = PROPS[at.id];
  for (const a of $$('.tree a')) a.hash === '#' + at.id ? a.setAttribute('aria-current', 'true') : a.removeAttribute('aria-current');
  $('#insp-title').textContent = name;
  $('#props').replaceChildren(...propList(groups), schemeGroup, schemeRow);
  $('#s-name').textContent = name;
  $('#s-hint').textContent = hint;
  if (tour) $('#testlabel').textContent = name;
}
let due = false;
const soon = () => { if (!due) { due = true; requestAnimationFrame(() => { due = false; follow(); }); } };

// Play goes through the sections by itself, until Stop or the reader takes over
let tour = 0;
function stopTour() {
  clearInterval(tour); tour = 0;
  $('#play').disabled = false; $('#stop').disabled = true;
  $('#testlabel').textContent = 'Tour';
}
function step() {
  const next = sections[sections.indexOf(current) + 1];
  if (!next) return stopTour();
  next.scrollIntoView();
}
$('#play').onclick = () => {
  if (current === sections.at(-1)) scrollTo(0, 0); else step();
  tour = setInterval(step, 5000);
  $('#play').disabled = true; $('#stop').disabled = false;
};
$('#stop').onclick = stopTour;
for (const e of ['wheel', 'touchmove', 'keydown']) addEventListener(e, () => tour && stopTour(), { passive: true });

follow();
addEventListener('scroll', soon, { passive: true });
addEventListener('resize', soon);

// Panels
function panel(name, on) {
  root.classList.toggle('no-' + name, !on);
  $('#t-' + name).setAttribute('aria-pressed', on);
  keep(name, on ? 'on' : 'off');
}
const small = matchMedia('(max-width: 899px)');
const menu = open => { root.classList.toggle('menu-open', open); $('#menu').setAttribute('aria-expanded', open); };
for (const name of ['scene', 'inspector']) {
  const t = $('#t-' + name), on = () => !root.classList.contains('no-' + name);
  t.setAttribute('aria-pressed', on());
  t.onclick = () => panel(name, !on());
  $(`[data-close=${name}]`).onclick = () => small.matches ? (menu(false), $('#menu').focus()) : (panel(name, false), t.focus());
}
$('#menu').onclick = () => menu(!root.classList.contains('menu-open'));
const wide = () => { $('#menu').tabIndex = small.matches ? 0 : -1; menu(false); };
small.addEventListener('change', wide); wide();
addEventListener('click', e => { if (!e.target.closest('#menu') && (!e.target.closest('#scene') || e.target.closest('.tree a'))) menu(false); });

// Tabs: arrow keys move between them
function tabs(list, pick) {
  const all = $$('[role=tab]', list);
  const choose = t => {
    for (const o of all) { o.setAttribute('aria-selected', o === t); o.tabIndex = o === t ? 0 : -1; }
    pick(t, all);
  };
  for (const t of all) {
    t.onclick = () => choose(t);
    t.onkeydown = e => {
      const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (d) { const n = all[(all.indexOf(t) + d + all.length) % all.length]; choose(n); n.focus(); }
    };
  }
  return choose;
}
const panes = (t, all) => { for (const o of all) document.getElementById(o.getAttribute('aria-controls')).hidden = o !== t; };
tabs($('.code .tabs'), panes);
const pickSystem = tabs($('.output .tabs'), panes);
const ua = navigator.userAgent;
if (/Windows/.test(ua)) pickSystem($('#o2')); else if (/Linux/.test(ua) && !/Android/.test(ua)) pickSystem($('#o3'));
tabs($('.shots .tabs'), t => {
  const img = $('#shot img');
  img.src = t.dataset.src; img.alt = t.dataset.alt;
  $('#shot').setAttribute('aria-labelledby', t.id);
});
$('#copy').onclick = async () => {
  const note = $('#copy span'), code = $('.output pre:not([hidden]) code');
  try { await navigator.clipboard.writeText(code.textContent); note.textContent = 'Copied'; }
  catch { getSelection().selectAllChildren(code); note.textContent = 'Selected'; }
  setTimeout(() => note.textContent = 'Copy', 1800);
};

$('#compare').oninput = e => $('.compare').style.setProperty('--x', e.target.value + '%');

// Material picker
const face = (el, i) => { el.style.setProperty('--c', i % 10); el.style.setProperty('--r', Math.floor(i / 10)); return el; };
const balls = MATERIALS.map((m, i) => {
  const b = make('button', { type: 'button' }, face(make('span', { className: 'ball' }), i), label(m));
  b.onclick = () => showMaterial(i);
  return b;
});
const none = make('p', { textContent: 'No material by that name.', hidden: true });
$('#balls').append(...balls, none);
function showMaterial(i) {
  balls.forEach((b, j) => b.setAttribute('aria-pressed', i === j));
  face($('#matball'), i);
  $('#matname').textContent = label(MATERIALS[i]);
  $('#matnote').textContent = `materials/${MATERIALS[i]}`;
}
showMaterial(MATERIALS.indexOf('cracked-lava'));
$('#matsearch').oninput = e => {
  const q = e.target.value.trim().toLowerCase();
  balls.forEach((b, i) => b.hidden = !label(MATERIALS[i]).toLowerCase().includes(q));
  none.hidden = balls.some(b => !b.hidden);
};

// Code colors, with the scheme's own for scripts
const WORDS = /^(local|function|end|return|open|class|extends|public|private|if|then|else|for|in|do|while|and|or|not|nil|true|false)$/;
const TOKEN = /(--.*)|("[^"]*"|`[^`]*`)|(\b\d+(?:\.\d+)?\b)|([A-Za-z_]\w*)|(\.\.|[=:+\-*/])|(\s+|.)/g;
for (const code of $$('pre code:not([data-plain])')) {
  const src = code.textContent, out = [];
  for (const m of src.matchAll(TOKEN)) {
    const [t, com, str, num, word, op] = m, before = src.slice(0, m.index), after = src[m.index + t.length];
    const kind = com ? 'com' : str ? 'str' : num ? 'num' : op ? 'op'
      : !word ? '' : WORDS.test(word) ? 'kw' : /: $/.test(before) || /(class|extends) $/.test(before) ? 'ty'
      : word === 'self' ? 'prop' : after === '(' ? 'fn' : /\.$/.test(before) ? 'prop' : '';
    out.push(kind ? make('span', { className: kind, textContent: t }) : t);
  }
  code.replaceChildren(...out);
}

// Search
const go = a => () => { if (a.hash && a.pathname === location.pathname) a.click(); else location.href = a.href; };
const commands = [
  ...$$('.tree a').map(a => ({ name: a.textContent.trim(), kind: 'Section', icon: $$('i', a).at(-1).className, run: go(a) })),
  ...$$('.files a').map(a => ({ name: a.textContent.trim(), kind: 'On GitHub', icon: $('i', a).className, run: go(a) })),
  ...SCHEMES.map(s => ({ name: s.name, kind: 'Color scheme', icon: 'i-palette purple', run: () => setScheme(s.id) })),
];
const box = $('#palette'), q = $('#q'), hits = $('#hits');
let shown = [], pick = 0;
function mark(i) {
  pick = i;
  [...hits.children].forEach((li, j) => li.setAttribute('aria-selected', i === j));
  const li = hits.children[i];
  if (li && shown.length) { q.setAttribute('aria-activedescendant', li.id); li.scrollIntoView({ block: 'nearest' }); } else q.removeAttribute('aria-activedescendant');
}
function run(c) { box.close(); c.run(); }
function list() {
  const words = q.value.toLowerCase().split(/\s+/).filter(Boolean);
  shown = commands.filter(c => words.every(w => (c.name + ' ' + c.kind).toLowerCase().includes(w)));
  hits.replaceChildren(...shown.map((c, i) => {
    const li = make('li', { id: 'hit' + i, onclick: () => run(c), onpointermove: () => pick !== i && mark(i) }, make('i', { className: c.icon }), c.name, make('span', { textContent: c.kind }));
    li.setAttribute('role', 'option');
    return li;
  }));
  if (!shown.length) hits.append(make('li', { textContent: 'Nothing found. Try a shorter word.' }));
  mark(0);
}
const find = () => { if (box.open) return; q.value = ''; box.showModal(); list(); q.focus(); };
$('#find').onclick = find;
q.oninput = list;
q.onkeydown = e => {
  const d = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (d && shown.length) { e.preventDefault(); mark((pick + d + shown.length) % shown.length); }
  if (e.key === 'Enter' && shown[pick]) { e.preventDefault(); run(shown[pick]); }
};
box.onclick = e => { if (e.target === box) box.close(); };
addEventListener('keydown', e => {
  if (e.key === 'Escape') menu(false);
  const typing = e.target.closest?.('input, select, textarea');
  if (e.key === 'F1' || (e.key === '/' && !typing && !e.metaKey && !e.ctrlKey) || (e.key === 'k' && (e.metaKey || e.ctrlKey))) { e.preventDefault(); find(); }
});
}
