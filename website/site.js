{
const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
const root = document.documentElement;
const make = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const label = key => { const s = key.replaceAll('-', ' '); return s[0].toUpperCase() + s.slice(1); };

// Top bar: solid once the page has moved, a menu on small windows
const scrolled = () => root.classList.toggle('scrolled', scrollY > 40);
addEventListener('scroll', scrolled, { passive: true }); scrolled();
const menu = open => { root.classList.toggle('open', open); $('#menu').setAttribute('aria-expanded', open); };
$('#menu').onclick = () => menu(!root.classList.contains('open'));
addEventListener('click', e => { if (!e.target.closest('#menu')) menu(false); });
addEventListener('keydown', e => { if (e.key === 'Escape') menu(false); });
const links = new Map($$('#nav a').map(a => [$(a.hash), a]));
const seen = new IntersectionObserver(entries => {
  for (const e of entries) e.isIntersecting ? links.get(e.target).setAttribute('aria-current', 'true') : links.get(e.target).removeAttribute('aria-current');
}, { rootMargin: '-45% 0px -54% 0px' });
for (const s of links.keys()) seen.observe(s);

// The opening picture moves, except for people who asked for less motion or less data, and on phones
const film = $('#film'), pause = $('#pause');
if (matchMedia('(prefers-reduced-motion: no-preference) and (min-width: 701px)').matches && !navigator.connection?.saveData) {
  let wanted = true;
  film.src = film.dataset.src;
  film.onplaying = () => { film.classList.add('on'); pause.hidden = false; };
  pause.onclick = () => { wanted = film.paused; wanted ? film.play() : film.pause(); pause.textContent = wanted ? 'Pause' : 'Play'; };
  new IntersectionObserver(([e]) => { e.isIntersecting && wanted ? film.play().catch(() => {}) : film.pause(); }).observe(film);
}

$('#compare').oninput = e => $('.compare').style.setProperty('--x', e.target.value + '%');

// Frames a second, from checks/renderer/results/0.21.0
const FPS = { Low: [314, 255, 292], Medium: [126, 102, 100], High: [96, 78, 68], Ultra: [87, 71, 60] };
const SCENES = ['Dark room', 'Outside', 'Fast movement, many effects'];
const bars = SCENES.map(name => {
  const n = make('dd'), bar = make('i');
  $('#fps').append(make('div', {}, make('dt', { textContent: name }), n, bar));
  return { n, bar };
});
const presets = Object.keys(FPS).map(name => {
  const b = make('button', { type: 'button', textContent: name, onclick: () => showFps(name) });
  $('#presets').append(b);
  return b;
});
function showFps(name) {
  for (const b of presets) b.setAttribute('aria-pressed', b.textContent === name);
  bars.forEach(({ n, bar }, i) => { n.textContent = FPS[name][i]; bar.style.setProperty('--w', FPS[name][i] / 3.2 + '%'); });
}
showFps('High');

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
tabs($('#layouts'), t => {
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

// Materials
const face = (el, i) => { el.style.setProperty('--c', i % 10); el.style.setProperty('--r', Math.floor(i / 10)); return el; };
const balls = MATERIALS.map((m, i) => {
  const b = make('button', { type: 'button', title: label(m), onclick: () => showMaterial(i) }, face(make('span', { className: 'ball' }), i));
  b.setAttribute('aria-label', label(m));
  return b;
});
$('#balls').append(...balls);
function showMaterial(i) {
  balls.forEach((b, j) => b.setAttribute('aria-pressed', i === j));
  face($('#matball'), i);
  $('#matname').textContent = label(MATERIALS[i]);
}
showMaterial(MATERIALS.indexOf('cracked-lava'));

// The editor's color schemes, on the example code
$('#schemecount').textContent = SCHEMES.length;
const schemes = SCHEMES.map(s => {
  const b = make('button', { type: 'button', title: s.name, onclick: () => showScheme(s) });
  b.setAttribute('aria-label', s.name);
  b.style.setProperty('--p', s.c.panel); b.style.setProperty('--a', s.c.accent);
  return b;
});
$('#schemes').append(...schemes);
function showScheme(s) {
  for (const k in s.c) $('#code').style.setProperty('--' + k, s.c[k]);
  $('#code').style.colorScheme = s.look;
  schemes.forEach((b, i) => b.setAttribute('aria-pressed', SCHEMES[i] === s));
}
showScheme(SCHEMES[0]);

// Code colors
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
}
