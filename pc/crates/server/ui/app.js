'use strict';

// Estado vindo do servidor: primeiro o `snapshot`, depois as mudanças (SSE em /api/events).
const S = {
  jobs: [],
  installed: { items: [], icons: {}, scanned_at: null, scanning: false, waiting_queue: false, error: null },
  library: { folders: [], files: [], items: [], scanned_at: null, scanning: false, progress: null },
  badges: {},
  settings: { ps4_ip: null, remote_access: false, lan_url: null },
  dialog: false, // a página está no próprio PC e o PC sabe abrir o diálogo de arquivos
};
// Estado só da página.
const UI = {
  tab: 'biblioteca',
  libFilter: 'all',
  libSearch: '',
  ps4Search: '',
  sending: new Set(), // caminhos com um "Instalar" a caminho do servidor
  busy: new Set(), // ids da fila com uma ação a caminho do servidor
  picking: false,
  ipDirty: false, // o campo do IP tem algo digitado e não salvo
  testing: false,
  test: null, // último resultado de "Testar conexão"
  allPaths: [], // o que o "Instalar tudo" do topo mandaria agora
};

const $ = (id) => document.getElementById(id);

// ---------- formatação ----------

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

function fmtSize(n) {
  if (!n) return '0 B';
  const u = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return n.toLocaleString('pt-BR', { maximumFractionDigits: i >= 3 ? 1 : 0 }) + ' ' + u[i];
}

function fmtAgo(secs) {
  if (!secs) return '';
  const d = Math.max(0, Date.now() / 1000 - secs);
  if (d < 60) return 'agora há pouco';
  if (d < 3600) return `há ${Math.floor(d / 60)} min`;
  if (d < 86400) return `há ${Math.floor(d / 3600)} h`;
  return `em ${new Date(secs * 1000).toLocaleDateString('pt-BR')}`;
}

function fmtRest(sec) {
  if (!sec) return '';
  if (sec < 60) return `${sec} s`;
  const m = Math.floor(sec / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}

const fmtVersion = (v) => (v ? `v${v}` : '');
const fmtPct = (p) => `${p.toLocaleString('pt-BR', { maximumFractionDigits: 1 })}%`;

function baseName(p) {
  return String(p).split(/[\\/]/).pop();
}

function plural(n, one, many) {
  return `${n.toLocaleString('pt-BR')} ${n === 1 ? one : many}`;
}

// "01.10" > "01.09"; partes numéricas comparadas como números.
function cmpVersion(a, b) {
  const pa = String(a || '').split('.').map(Number);
  const pb = String(b || '').split('.').map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] || 0) - (pb[i] || 0);
    if (d) return d;
  }
  return 0;
}

const ROLE_LABEL = { base: 'Jogo', patch: 'Atualização', dlc: 'DLC', other: 'Outro' };
const ROLE_ORDER = { base: 0, patch: 1, dlc: 2, other: 3 };
const INSTALLED_ROLE = { game: 'base', patch: 'patch', dlc: 'dlc' };
// Tipo que o servidor dá à DLC só licença (PkgKind::DlcLicense): ainda não instalável (T035).
const KIND_LICENSE = 'DLC (licença)';

const STATE_LABEL = {
  queued: 'Na fila',
  preparing: 'Preparando o console',
  sending: 'Enviando ao console',
  transferring: 'Transferindo',
  installing: 'Instalando',
  done: 'Concluído',
  failed: 'Falhou',
  paused: 'Pausado',
  cancelled: 'Cancelado',
};
const ACTIVE = new Set(['preparing', 'sending', 'transferring', 'installing']);
const FINISHED = new Set(['done', 'failed', 'cancelled']);
const REQUEST_LABEL = { pause: 'Pausando…', resume: 'Retomando…', cancel: 'Cancelando…' };

// Ícone do conjunto em index.html (<symbol id="i-…">).
const ic = (name) => `<svg class="ic" aria-hidden="true"><use href="#i-${name}"/></svg>`;

// Ações de cada estado: [ação, texto, ícone]. Com ícone, o botão é só o ícone (o texto vai no
// aria-label e na dica); sem ícone, o texto aparece. "Cancelar" de quem já está no console pede
// confirmação.
const JOB_ACTIONS = {
  queued: [['remove', 'Tirar da fila', 'x']],
  preparing: [['cancel', 'Cancelar', 'stop']],
  sending: [['cancel', 'Cancelar', 'stop']],
  transferring: [['pause', 'Pausar', 'pause'], ['cancel', 'Cancelar', 'stop']],
  installing: [],
  paused: [['resume', 'Retomar', 'play'], ['cancel', 'Cancelar', 'stop']],
  failed: [['retry', 'Tentar de novo', null], ['remove', 'Tirar da fila', 'x']],
  cancelled: [['retry', 'Tentar de novo', null], ['remove', 'Tirar da fila', 'x']],
  done: [],
};

function coverHtml(src, title) {
  if (src) return `<div class="cover"><img src="${esc(src)}" alt="" loading="lazy"></div>`;
  const words = String(title || '?').replace(/[^\p{L}\p{N} ]/gu, ' ').split(/\s+/).filter(Boolean);
  const ini = (words[0]?.[0] || '?') + (words[1]?.[0] || '');
  return `<div class="cover"><span class="initials">${esc(ini.toUpperCase())}</span></div>`;
}

const libIcon = (name) => (name ? `/api/library/icons/${name}.png` : null);

function installedIcon(item) {
  const ref = item.icon_path && S.installed.icons?.[item.icon_path];
  return ref ? `/api/installed/icons/${ref.name}.png` : null;
}

// ---------- informações por Title ID ----------

// Nome e ícone do jogo: o jogo base vence, depois o update; o instalado completa o que falta.
function titleInfo() {
  const info = new Map();
  const put = (tid, rank, title, icon) => {
    if (!tid) return;
    const cur = info.get(tid) || { title: null, icon: null, tRank: 9, iRank: 9 };
    if (title && rank < cur.tRank) { cur.title = title; cur.tRank = rank; }
    if (icon && rank < cur.iRank) { cur.icon = icon; cur.iRank = rank; }
    info.set(tid, cur);
  };
  for (const it of S.library.items) {
    if (it.error) continue;
    const rank = { base: 0, patch: 1, dlc: 5, other: 6 }[it.role] ?? 6;
    put(it.title_id, rank, it.title, libIcon(it.icon));
  }
  for (const it of S.installed.items) {
    const rank = { game: 2, patch: 3, dlc: 7 }[it.kind] ?? 7;
    put(it.title_id, rank, it.title, installedIcon(it));
  }
  return info;
}

// Versão do jogo no console por Title ID: a do update instalado, senão a do jogo.
function installedVersions() {
  const v = new Map();
  for (const it of S.installed.items) {
    if (it.kind !== 'game' && it.kind !== 'patch') continue;
    const cur = v.get(it.title_id);
    if (!cur || (it.kind === 'patch' && cur.kind === 'game') || (it.kind === cur.kind && cmpVersion(it.version, cur.version) > 0)) {
      v.set(it.title_id, { kind: it.kind, version: it.version });
    }
  }
  return v;
}

function groupBy(items, keyOf) {
  const groups = new Map();
  for (const it of items) {
    const k = keyOf(it);
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(it);
  }
  return groups;
}

// Item da fila de cada arquivo: o que ainda não terminou, senão o último que falhou ou foi
// cancelado (concluído não aparece: o selo "Instalado" já diz).
function jobsByPath() {
  const m = new Map();
  for (const j of S.jobs) {
    if (j.state === 'done') continue;
    const cur = m.get(j.path);
    const open = !FINISHED.has(j.state);
    const curOpen = cur && !FINISHED.has(cur.state);
    if (!cur || (open && !curOpen) || (open === curOpen && (j.updated_at || 0) > (cur.updated_at || 0))) {
      m.set(j.path, j);
    }
  }
  return m;
}

// ---------- regras do "Instalar" ----------

// Pode ir para a fila? `baseComing`: o jogo base vai no mesmo envio.
// Devolve null (pode) ou o motivo de não poder.
function blockReason(it, baseComing = false) {
  if (it.kind === KIND_LICENSE) return 'DLC só de licença: ainda não dá para instalar por aqui.';
  const st = S.badges[it.id];
  switch (st?.badge) {
    case 'installed': return 'Já está no PS4 nesta versão.';
    case 'older': return `O PS4 tem uma versão mais nova${st.installed_version ? ` (v${st.installed_version})` : ''}.`;
    case 'base_missing': return baseComing ? null : 'Instale o jogo base antes.';
    default: return null;
  }
}

// O que o "Instalar tudo" de um grupo manda: o jogo base, só o update mais novo (são cumulativos)
// e as DLCs, deixando de fora o que já está no console, na fila ou não é instalável.
function installSet(items, jobs) {
  const free = items.filter((it) => !it.error && !it.orphan && !openJob(jobs.get(it.path)));
  const base = free.find((it) => it.role === 'base' && !blockReason(it));
  const baseComing = !!base;
  const out = [];
  if (base) out.push(base);
  const patches = free.filter((it) => it.role === 'patch' && !blockReason(it, baseComing));
  if (patches.length) out.push(patches.reduce((a, b) => (cmpVersion(b.version, a.version) > 0 ? b : a)));
  for (const it of free) {
    if ((it.role === 'dlc' || it.role === 'other') && !blockReason(it, baseComing)) out.push(it);
  }
  return out;
}

const openJob = (j) => (j && !FINISHED.has(j.state) ? j : null);

// ---------- Biblioteca ----------

function libMatches(it, q, job) {
  if (q) {
    const hay = `${it.title || ''} ${it.title_id || ''} ${it.content_id || ''} ${baseName(it.path)}`.toLowerCase();
    if (!hay.includes(q)) return false;
  }
  if (UI.libFilter === 'active') return !!job;
  if (it.orphan) return UI.libFilter === 'all';
  const b = S.badges[it.id]?.badge;
  switch (UI.libFilter) {
    case 'new': return b === 'new' || b === 'base_missing';
    case 'update': return b === 'update';
    case 'installed': return b === 'installed' || b === 'older';
    default: return true;
  }
}

// Primeira linha do arquivo: selo do tipo e o que distingue o arquivo dentro do jogo (a versão para
// jogo e atualização, o nome para DLC).
function fileLine(role, title, version) {
  const byVersion = role === 'base' || role === 'patch';
  const name = byVersion ? fmtVersion(version) : title;
  return `<div class="line"><span class="kind ${role}">${ROLE_LABEL[role]}</span>`
    + (name ? `<b${byVersion ? ' class="mono"' : ''}>${esc(name)}</b>` : '')
    + (!byVersion && version ? `<span class="v">${esc(fmtVersion(version))}</span>` : '')
    + '</div>';
}

// Coluna da situação sem item na fila: só três estados (Instalado, Não instalado, Base ausente).
// Atualização mais nova que a do console conta como não instalada; mais velha, como instalada.
function statusHtml(it) {
  const st = S.badges[it.id];
  const v = st?.installed_version;
  switch (st?.badge) {
    case 'new': return '<span class="st mark none">Não instalado</span>';
    case 'update': return `<span class="st mark none"${v ? ` title="No PS4: v${esc(v)}"` : ''}>Não instalado</span>`;
    case 'installed': return '<span class="st mark ok">Instalado</span>';
    case 'older': return `<span class="st mark ok" title="O PS4 tem uma versão mais nova${v ? ` (v${esc(v)})` : ''}">Instalado</span>`;
    case 'base_missing': return '<span class="st mark warn" title="O jogo base não está no PS4 nem na fila">Base ausente</span>';
    default: return '';
  }
}

// Estados com porcentagem (no bloco "agora" ela aparece grande, fora do texto).
const hasPct = (j) => j.state === 'transferring' || j.state === 'installing' || j.state === 'paused';

function jobText(j, withPct = true) {
  const bits = [j.request ? REQUEST_LABEL[j.request] || 'Aguardando…' : STATE_LABEL[j.state] || j.state];
  const pct = Math.max(0, Math.min(100, j.progress?.percent || 0));
  if (withPct && hasPct(j)) bits.push(fmtPct(pct));
  if (j.state === 'transferring' && j.progress?.speed) bits.push(`${fmtSize(j.progress.speed)}/s`);
  if (j.state === 'transferring' && j.progress?.rest_sec) bits.push(`falta ${fmtRest(j.progress.rest_sec)}`);
  return bits.join(' · ');
}

function jobPct(j) {
  return Math.max(0, Math.min(100, j.progress?.percent || 0));
}

// O que muda o desenho da linha além do progresso: igual = só atualiza número e barra.
function jobSig(j) {
  return [j.state, j.request, j.error, j.step, j.base_missing, UI.busy.has(j.id)].join('|');
}

function jobStateHtml(j) {
  const cls = j.state === 'failed' ? ' bad' : j.state === 'cancelled' ? ' faint' : ACTIVE.has(j.state) ? ' acc' : '';
  const bar = ['queued', 'failed', 'cancelled'].includes(j.state) ? '' : `<div class="prog${j.state === 'paused' ? ' paused' : ''}"><i style="width:${jobPct(j)}%"></i></div>`;
  return `<div class="st${j.state === 'failed' ? ' mark' : ''}${cls}" data-jtext>${esc(jobText(j))}</div>${bar}`;
}

function jobActionsHtml(j) {
  if (j.request) return '';
  const busy = UI.busy.has(j.id);
  return (JOB_ACTIONS[j.state] || []).map(([act, label, icon]) => (icon
    ? `<button class="btn small icon flat" data-job="${esc(j.id)}" data-act="${act}" aria-label="${label}" title="${label}" ${busy ? 'disabled' : ''}>${ic(icon)}</button>`
    : `<button class="btn small" data-job="${esc(j.id)}" data-act="${act}" ${busy ? 'disabled' : ''}>${ic('refresh')}${label}</button>`)).join('');
}

function libRow(it, job) {
  const sub = [baseName(it.path), fmtSize(it.size), it.parts > 1 ? `${it.parts} partes` : '', it.required_firmware ? `firmware ${it.required_firmware}+` : '']
    .filter(Boolean).join(' · ');
  let state;
  let actions;
  let detail = '';
  if (job) {
    state = jobStateHtml(job);
    actions = jobActionsHtml(job);
    if (job.error) detail = `<div class="sub err">${esc(job.error)}</div>`;
    else if (job.base_missing && job.state === 'queued') detail = '<div class="sub step">Sem o jogo base no PS4 nem na fila</div>';
    else if (job.step && (ACTIVE.has(job.state) || job.state === 'queued') && job.step.toLowerCase() !== (STATE_LABEL[job.state] || '').toLowerCase()) {
      detail = `<div class="sub step">${esc(job.step)}</div>`;
    }
  } else {
    state = statusHtml(it);
    const why = blockReason(it);
    const sending = UI.sending.has(it.path);
    actions = why
      ? `<button class="btn small icon off" aria-disabled="true" aria-label="Instalar" data-why="${esc(why)}" title="${esc(why)}">${ic('install')}</button>`
      : `<button class="btn small icon go" data-install="${esc(it.path)}" aria-label="Instalar" title="Instalar no PS4" ${sending ? 'disabled' : ''}>${ic('install')}</button>`;
  }
  return `<li class="row" title="${esc(it.path)}"${job ? ` data-jobrow="${esc(job.id)}" data-sig="${esc(jobSig(job))}"` : ''}>
    <div class="name">${fileLine(it.role || 'other', it.title || baseName(it.path), it.version)}
      <div class="sub">${esc(sub)}</div>${detail}</div>
    <div class="state">${state}</div>
    <div class="actions">${actions}</div>
  </li>`;
}

// Itens da fila cujo arquivo não está (mais) na biblioteca: aparecem como linhas próprias.
function orphanItems(libPaths) {
  return S.jobs
    .filter((j) => j.state !== 'done' && !libPaths.has(j.path))
    .map((j) => ({
      id: `job:${j.id}`, orphan: true, path: j.path, size: j.size, title: j.title, title_id: j.title_id,
      role: j.role || 'other', version: j.version, kind: j.kind,
    }));
}

function renderLibrary() {
  const lib = S.library;
  const info = titleInfo();
  const versions = installedVersions();
  const jobs = jobsByPath();
  const q = UI.libSearch.trim().toLowerCase();

  const good = lib.items.filter((it) => !it.error);
  const bad = lib.items.filter((it) => it.error);
  const all = good.concat(orphanItems(new Set(lib.items.map((it) => it.path))));

  // Situação da varredura.
  let status;
  if (lib.scanning) {
    status = lib.progress ? `Lendo os PKGs… ${lib.progress.done} de ${lib.progress.total}` : 'Procurando PKGs…';
  } else if (lib.scanned_at) {
    status = `${plural(good.length, 'PKG', 'PKGs')} · atualizada ${fmtAgo(lib.scanned_at)}`;
  } else {
    status = '';
  }
  if (!S.installed.scanned_at) status += (status ? ' · ' : '') + 'PS4 ainda não lido';
  $('lib-status').textContent = status;
  $('lib-scan').disabled = lib.scanning;
  $('lib-scan').classList.toggle('busy', lib.scanning);
  showPickButtons();
  const terminated = S.jobs.filter((j) => FINISHED.has(j.state)).length;
  $('queue-clear').hidden = UI.libFilter !== 'active' || !S.jobs.some((j) => j.state === 'failed' || j.state === 'cancelled');
  $('queue-clear').disabled = !terminated;

  const list = $('lib-list');
  if (!lib.folders.length && !lib.files.length && !S.jobs.length) {
    list.innerHTML = S.dialog
      ? `<div class="empty"><b>Nenhuma pasta cadastrada</b>
        Escolha a pasta com seus PKGs (as subpastas entram junto) ou arquivos soltos.
        <span class="emptyacts"><button class="btn primary" data-pick="folder">Escolher pasta</button>
        <button class="btn" data-pick="files">Adicionar arquivos</button></span></div>`
      : `<div class="empty"><b>Nenhuma pasta cadastrada</b>
        Cadastre as pastas com seus PKGs em <a href="#config">Configurações</a>.</div>`;
    renderAll([], jobs);
    return;
  }

  const visible = all.filter((it) => libMatches(it, q, jobs.get(it.path)));
  const groups = groupBy(visible, (it) => it.title_id || `?${it.id}`);
  const queuePos = new Map(S.jobs.map((j, i) => [j.path, i]));
  const blocks = [...groups.entries()].map(([tid, items]) => {
    const real = tid.startsWith('?') ? null : tid;
    const inf = (real && info.get(real)) || {};
    const title = inf.title || items[0].title || baseName(items[0].path);
    items.sort((a, b) => ROLE_ORDER[a.role] - ROLE_ORDER[b.role]
      || (a.role === 'patch' ? cmpVersion(b.version, a.version) : 0)
      || (a.title || '').localeCompare(b.title || '', 'pt-BR'));
    const pos = Math.min(...items.map((it) => queuePos.get(it.path) ?? 1e9));
    return { tid: real, title, icon: inf.icon, items, pos };
  });
  // Instalando: na ordem da fila. Os outros filtros: por nome.
  blocks.sort((a, b) => (UI.libFilter === 'active' ? a.pos - b.pos : 0) || a.title.localeCompare(b.title, 'pt-BR', { sensitivity: 'base' }));

  const toInstall = [];
  let html = blocks.map((g) => {
    const set = installSet(g.items, jobs);
    toInstall.push(...set);
    const iv = g.tid && versions.get(g.tid);
    const size = set.reduce((n, it) => n + (it.size || 0), 0);
    const live = g.items.some((it) => { const j = jobs.get(it.path); return j && (ACTIVE.has(j.state) || j.state === 'paused'); });
    const label = [g.tid, iv ? `${fmtVersion(iv.version) || 'instalado'} no PS4` : '', plural(g.items.length, 'pacote', 'pacotes')].filter(Boolean);
    return `<article class="game${live ? ' live' : ''}">
      ${coverHtml(g.icon, g.title)}
      <div class="game-body">
        <div class="game-head"><h3>${esc(g.title)}</h3>
          <span class="spacer"></span>
          ${set.length > 1 ? `<button class="btn small" data-installset="${esc(JSON.stringify(set.map((it) => it.path)))}"
            title="${esc(`${plural(set.length, 'PKG', 'PKGs')} · ${fmtSize(size)}`)}">${ic('install')}Instalar tudo</button>` : ''}
        </div>
        <div class="label">${esc(label.join(' · '))}</div>
        <ul class="rows">${g.items.map((it) => libRow(it, jobs.get(it.path))).join('')}</ul>
      </div>
    </article>`;
  }).join('');

  if (!blocks.length) {
    if (UI.libFilter === 'active' && !q) html = '<div class="empty"><b>Nada instalando</b>Use Instalar num jogo para mandar ao PS4.</div>';
    else if (good.length) html = '<div class="empty"><b>Nada encontrado</b>Nenhum PKG combina com a busca ou o filtro.</div>';
    else html = lib.scanning ? '<div class="empty"><b>Lendo as pastas…</b></div>' : '<div class="empty"><b>Nenhum PKG encontrado</b>As pastas cadastradas não têm arquivos .pkg.</div>';
  }
  if (bad.length && UI.libFilter !== 'active') {
    html += `<details class="problems"><summary>${plural(bad.length, 'arquivo com problema', 'arquivos com problema')}</summary>
      <ul class="rows">${bad.map((it) => `<li class="row simple err" title="${esc(it.path)}">
        <div class="name"><b>${esc(baseName(it.path))}</b><div class="sub">${esc(it.error)}</div></div>
        <div class="st">${esc(fmtSize(it.size))}</div><div></div></li>`).join('')}</ul></details>`;
  }
  list.innerHTML = html;
  renderAll(toInstall, jobs);
}

// "Instalar tudo" do topo: o que estiver filtrado.
function renderAll(items) {
  UI.allPaths = items.map((it) => it.path);
  const size = items.reduce((n, it) => n + (it.size || 0), 0);
  $('lib-alltext').textContent = items.length ? `${plural(items.length, 'PKG', 'PKGs')} · ${fmtSize(size)}` : '';
  $('lib-all').disabled = !items.length || UI.sending.size > 0;
  $('lib-all').hidden = UI.libFilter === 'active';
  $('lib-alltext').hidden = UI.libFilter === 'active';
}

async function install(paths, what) {
  paths = paths.filter((p) => !UI.sending.has(p));
  if (!paths.length) return;
  for (const p of paths) UI.sending.add(p);
  draw();
  try {
    const r = await api('POST', '/api/jobs', { paths });
    const n = r.added.length + r.retried.length;
    if (n) toast(what || (n === 1 ? 'Na fila para instalar.' : `${plural(n, 'item', 'itens')} na fila para instalar.`));
    else if (r.ignored.length) toast(r.ignored.length === 1 ? 'Já estava na fila.' : 'Já estavam na fila.');
    for (const e of r.errors) toast(`${baseName(e.path)}: ${e.error}`, true);
  } catch (e) {
    toast(e.message, true);
  } finally {
    for (const p of paths) UI.sending.delete(p);
    draw();
  }
}

function installAll() {
  const paths = UI.allPaths.slice();
  if (!paths.length) return;
  if (paths.length > 1 && !confirm(`Mandar ${$('lib-alltext').textContent} para o PS4?`)) return;
  install(paths, `${plural(paths.length, 'item', 'itens')} na fila para instalar.`);
}

// ---------- O que está instalando (menu lateral) ----------

function renderNow() {
  const open = S.jobs.filter((j) => !FINISHED.has(j.state));
  const failed = [...jobsByPath().values()].filter((j) => j.state === 'failed').length;
  $('count-active').textContent = open.length || '';
  const el = $('now');
  if (!open.length && !failed) { el.hidden = true; return; }
  el.hidden = false;
  const cur = open.find((j) => ACTIVE.has(j.state)) || open.find((j) => j.state === 'paused');
  const info = cur && titleInfo().get(cur.title_id);
  const waiting = open.filter((j) => j !== cur).length;
  const bits = [];
  if (waiting) bits.push(`${plural(waiting, 'esperando', 'esperando')}`);
  if (failed) bits.push(plural(failed, 'falhou', 'falharam'));
  el.innerHTML = cur
    ? `<span class="route${cur.state === 'transferring' ? ' moving' : ''}" aria-hidden="true"><b>PC</b><i></i><b>PS4</b></span>
       <span class="t">${esc(info?.title || cur.title)}</span>
       ${hasPct(cur) ? `<span class="pct" data-nowpct>${esc(fmtPct(jobPct(cur)))}</span>` : ''}
       <div class="prog${cur.state === 'paused' ? ' paused' : ''}"><i style="width:${jobPct(cur)}%"></i></div>
       <span class="s" data-nowtext>${esc(jobText(cur, !hasPct(cur)))}</span>
       ${bits.length ? `<span class="s">${esc(bits.join(' · '))}</span>` : ''}`
    : `<span class="t">${open.length ? 'Na fila' : 'Instalação'}</span><span class="s">${esc(bits.join(' · '))}</span>`;
  el.dataset.job = cur?.id || '';
}

// ---------- No PS4 ----------

function renderInstalled() {
  const inst = S.installed;
  const info = titleInfo();

  const parts = [];
  if (inst.scanning) parts.push('Lendo o console…');
  else if (inst.waiting_queue) parts.push('Leitura esperando a fila liberar');
  if (inst.scanned_at) parts.push(`${plural(inst.items.length, 'item', 'itens')} · lido ${fmtAgo(inst.scanned_at)}`);
  $('ps4-status').innerHTML = esc(parts.join(' · ')) + (inst.error ? `${parts.length ? ' · ' : ''}<span class="err">${esc(inst.error)}</span>` : '');
  $('ps4-scan').disabled = inst.scanning;
  $('ps4-scan').classList.toggle('busy', inst.scanning);

  const list = $('ps4-list');
  if (!inst.scanned_at) {
    list.innerHTML = `<div class="empty"><b>${inst.scanning ? 'Lendo o console…' : 'O console ainda não foi lido'}</b>
      A lista vem do FTP do GoldHEN (porta 2121). Deixe o PS4 ligado, com o GoldHEN carregado.</div>`;
    return;
  }
  if (!inst.items.length) {
    list.innerHTML = '<div class="empty"><b>Nada instalado</b>Nenhum jogo, atualização ou DLC no console.</div>';
    return;
  }
  const q = UI.ps4Search.trim().toLowerCase();
  const visible = inst.items.filter((it) => !q || `${it.title || ''} ${it.title_id} ${it.content_id || ''}`.toLowerCase().includes(q));
  const groups = groupBy(visible, (it) => it.title_id);
  const versions = installedVersions();
  const blocks = [...groups.entries()].map(([tid, items]) => {
    const inf = info.get(tid) || {};
    items.sort((a, b) => ROLE_ORDER[INSTALLED_ROLE[a.kind]] - ROLE_ORDER[INSTALLED_ROLE[b.kind]] || (a.title || '').localeCompare(b.title || '', 'pt-BR'));
    const game = items.find((i) => i.kind === 'game');
    return { tid, title: game?.title || inf.title || tid, icon: (game && installedIcon(game)) || inf.icon, items };
  });
  blocks.sort((a, b) => a.title.localeCompare(b.title, 'pt-BR', { sensitivity: 'base' }));
  if (!blocks.length) {
    list.innerHTML = '<div class="empty"><b>Nada encontrado</b>Nenhum item combina com a busca.</div>';
    return;
  }
  list.innerHTML = blocks.map((g) => {
    const iv = versions.get(g.tid);
    const label = [g.tid, iv?.version ? fmtVersion(iv.version) : '', plural(g.items.length, 'pacote', 'pacotes')].filter(Boolean);
    return `<article class="game">
    ${coverHtml(g.icon, g.title)}
    <div class="game-body"><div class="game-head"><h3>${esc(g.title)}</h3></div>
    <div class="label">${esc(label.join(' · '))}</div>
    <ul class="rows">${g.items.map((it) => {
      const role = INSTALLED_ROLE[it.kind] || 'other';
      const sub = it.error || it.content_id || it.pkg_path;
      return `<li class="row simple${it.error ? ' err' : ''}" title="${esc(it.pkg_path)}">
        <div class="name">${fileLine(role, it.title || it.dlc_label || 'DLC', it.version)}
          <div class="sub">${esc(sub)}</div></div>
        <div class="st mono">${esc(fmtSize(it.size))}</div>
        <div class="st faint">${it.storage === 'external' ? 'HD externo' : 'Interno'}</div>
      </li>`;
    }).join('')}</ul></div>
  </article>`;
  }).join('');
}

// ---------- Configurações ----------

const CHECK_ICON = { ok: '✓', warn: '!', fail: '✕', skip: '–' };

// Botões do diálogo do sistema: só aparecem para quem está no próprio PC.
function showPickButtons() {
  for (const b of document.querySelectorAll('[data-pick]')) {
    b.hidden = !S.dialog;
    b.disabled = UI.picking;
  }
}

// Abre o diálogo no PC e acrescenta o escolhido (arquivos avulsos ou uma pasta).
async function pick(kind) {
  if (UI.picking) return;
  UI.picking = true;
  showPickButtons();
  toast(kind === 'folder' ? 'Escolha a pasta na janela que abriu no PC.' : 'Escolha os arquivos na janela que abriu no PC.');
  try {
    const r = await api('POST', '/api/library/pick', { kind });
    if (r.cancelled) return;
    for (const x of r.errors) toast(`${baseName(x.path)}: ${x.error}`, true);
    const n = r.added.length;
    if (kind === 'folder') {
      if (n) toast('Pasta adicionada; lendo os PKGs.');
      else if (r.ignored.length) toast('Essa pasta já está na biblioteca.');
    } else {
      if (n) toast(`${plural(n, 'arquivo adicionado', 'arquivos adicionados')}; lendo os PKGs.`);
      if (r.ignored.length) toast(r.ignored.length === 1 ? 'Um arquivo já estava na biblioteca.' : `${r.ignored.length} arquivos já estavam na biblioteca.`);
    }
  } catch (err) {
    toast(err.message, true);
  } finally {
    UI.picking = false;
    showPickButtons();
  }
}

function renderConfig() {
  showPickButtons();
  const st = S.settings;
  if (!UI.ipDirty && document.activeElement !== $('cfg-ip')) $('cfg-ip').value = st.ps4_ip || '';
  $('cfg-test').disabled = UI.testing;
  $('cfg-test').textContent = UI.testing ? 'Testando…' : 'Testar conexão';
  const checks = $('cfg-checks');
  if (UI.testing) {
    checks.hidden = false;
    checks.innerHTML = '<li class="wait">Conversando com o console; leva alguns segundos…</li>';
  } else if (UI.test) {
    const t = UI.test;
    checks.hidden = false;
    checks.innerHTML = [['Console', t.console], ['Payload', t.payload], ['FTP', t.ftp]]
      .map(([name, c]) => `<li class="${esc(c.status)}"><span class="ic">${CHECK_ICON[c.status] || ''}</span>
        <b>${name}</b><span class="t">${esc(c.text)}</span></li>`).join('')
      + (t.ip !== st.ps4_ip ? `<li class="wait">Testado em ${esc(t.ip)}${st.ps4_ip ? ` (o salvo é ${esc(st.ps4_ip)})` : ' (ainda não salvo)'}.</li>` : '');
  } else {
    checks.hidden = true;
  }
  $('cfg-remote').checked = st.remote_access;
  const lan = $('cfg-lanurl');
  lan.hidden = !st.remote_access;
  lan.innerHTML = st.lan_url
    ? `No outro aparelho, abra <a href="${esc(st.lan_url)}">${esc(st.lan_url)}</a>`
    : 'Não achei o endereço deste PC na rede.';

  const lib = S.library;
  $('cfg-folders').innerHTML = lib.folders.length
    ? lib.folders.map((f) => `<li><span class="p">${esc(f.path)}</span>
        <span class="n${f.error ? ' err' : ''}">${f.error ? esc(f.error) : f.count == null ? '' : esc(plural(f.count, 'PKG', 'PKGs'))}</span>
        <button class="btn small icon flat" data-rmfolder="${esc(f.path)}" aria-label="Remover pasta" title="Tirar da biblioteca">${ic('trash')}</button></li>`).join('')
    : '<li class="none">Nenhuma pasta cadastrada.</li>';
  const errs = new Map(lib.items.filter((i) => i.error).map((i) => [i.path, i.error]));
  $('cfg-files').innerHTML = lib.files.length
    ? lib.files.map((p) => `<li><span class="p">${esc(p)}</span>
        ${errs.has(p) ? `<span class="n err">${esc(errs.get(p))}</span>` : ''}
        <button class="btn small icon flat" data-rmfile="${esc(p)}" aria-label="Remover arquivo" title="Tirar da biblioteca">${ic('trash')}</button></li>`).join('')
    : '<li class="none">Nenhum arquivo avulso.</li>';
}

// ---------- desenho ----------

let drawQueued = false;
function draw() {
  if (drawQueued) return;
  drawQueued = true;
  requestAnimationFrame(() => {
    drawQueued = false;
    renderCounts();
    renderNow();
    ({ biblioteca: renderLibrary, ps4: renderInstalled, config: renderConfig })[UI.tab]();
  });
}

// Só o progresso mudou: atualiza número e barra na linha e no menu, sem redesenhar a lista (o
// progresso chega a cada segundo; redesenhar tudo perderia cliques e o foco). Só é chamada quando o
// resto do item não mudou, então o que aparece e onde continua igual.
function patchJob(j) {
  const now = $('now');
  if (now.dataset.job === j.id) {
    const t = now.querySelector('[data-nowtext]');
    const pct = now.querySelector('[data-nowpct]');
    const bar = now.querySelector('.prog > i');
    if (t) t.textContent = jobText(j, !hasPct(j));
    if (pct) pct.textContent = fmtPct(jobPct(j));
    if (bar) bar.style.width = `${jobPct(j)}%`;
  }
  if (UI.tab !== 'biblioteca') return true;
  const row = document.querySelector(`[data-jobrow="${CSS.escape(j.id)}"]`);
  if (!row) return true; // fora da busca ou do filtro
  if (row.dataset.sig !== jobSig(j)) return false;
  const t = row.querySelector('[data-jtext]');
  const bar = row.querySelector('.prog > i');
  if (t) t.textContent = jobText(j);
  if (bar) bar.style.width = `${jobPct(j)}%`;
  return true;
}

function renderCounts() {
  $('noip').hidden = !CONN.live || !!S.settings.ps4_ip || UI.tab === 'config';
  $('count-biblioteca').textContent = S.library.items.filter((it) => !it.error).length || '';
  $('count-ps4').textContent = S.installed.items.length || '';
  $('side-ip').textContent = S.settings.ps4_ip ? `PS4 ${S.settings.ps4_ip}` : 'PS4 sem IP';
}

function setFilter(f) {
  UI.libFilter = f;
  for (const x of $('lib-filter').children) x.classList.toggle('on', x.dataset.filter === f);
}

function showTab(tab) {
  if (tab === 'fila' || tab === 'instalando') { // endereço antigo da aba Fila
    setFilter('active');
    tab = 'biblioteca';
  }
  if (!['biblioteca', 'ps4', 'config'].includes(tab)) tab = 'biblioteca';
  UI.tab = tab;
  for (const a of document.querySelectorAll('.nav a')) {
    if (a.dataset.tab === tab) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  }
  for (const s of document.querySelectorAll('.tab')) s.hidden = s.id !== `tab-${tab}`;
  draw();
}

// ---------- servidor ----------

async function api(method, url, body) {
  const r = await fetch(url, {
    method,
    headers: body ? { 'Content-Type': 'application/json' } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { /* corpo não é JSON */ }
  if (!r.ok) throw new Error(data?.error || `erro ${r.status}`);
  return data;
}

function toast(msg, err = false) {
  const el = document.createElement('div');
  el.className = `toast${err ? ' err' : ''}`;
  el.textContent = msg;
  $('toasts').append(el);
  setTimeout(() => el.remove(), err ? 8000 : 4000);
}

function setConn(cls, txt) {
  const c = $('conn');
  c.className = `conn ${cls}`;
  c.querySelector('.txt').textContent = txt;
}

async function testConnection() {
  if (UI.testing) return;
  UI.testing = true;
  draw();
  try {
    UI.test = await api('POST', '/api/settings/test', { ps4_ip: $('cfg-ip').value });
  } catch (e) {
    UI.test = null;
    toast(e.message, true);
  } finally {
    UI.testing = false;
    draw();
  }
}

// ---------- ações da fila ----------

async function jobAction(id, act) {
  const j = S.jobs.find((x) => x.id === id);
  if (!j || UI.busy.has(id)) return;
  if (act === 'cancel' && j.task_id != null
      && !confirm(`Cancelar a instalação de "${j.title}"?\nA tarefa sai do console e o que já foi transferido se perde.`)) {
    return;
  }
  UI.busy.add(id);
  draw();
  try {
    if (act === 'remove') await api('DELETE', `/api/jobs/${encodeURIComponent(id)}`);
    else await api('POST', `/api/jobs/${encodeURIComponent(id)}/${act}`);
    // O novo estado chega pelo SSE.
  } catch (e) {
    toast(e.message, true);
  } finally {
    UI.busy.delete(id);
    draw();
  }
}

function onEvent(ev) {
  switch (ev.type) {
    case 'ping':
      return;
    case 'snapshot':
      // Executável novo (interface diferente): recarrega para pegar a página nova.
      if (CONN.ui && ev.ui && ev.ui !== CONN.ui) {
        location.reload();
        return;
      }
      CONN.ui = ev.ui;
      CONN.retry = 0;
      setLive(true);
      S.jobs = ev.jobs;
      S.installed = ev.installed;
      S.library = ev.library;
      S.badges = ev.badges;
      S.settings = ev.settings;
      S.dialog = !!ev.dialog;
      break;
    case 'settings':
      S.settings = ev.settings;
      break;
    case 'job': {
      const i = S.jobs.findIndex((j) => j.id === ev.job.id);
      const old = i >= 0 ? S.jobs[i] : null;
      if (i >= 0) S.jobs[i] = ev.job; else S.jobs.push(ev.job);
      if (old && jobSig(old) === jobSig(ev.job) && patchJob(ev.job)) return;
      break;
    }
    case 'removed':
      S.jobs = S.jobs.filter((j) => j.id !== ev.id);
      break;
    case 'order': {
      const pos = new Map(ev.ids.map((id, i) => [id, i]));
      S.jobs.sort((a, b) => (pos.get(a.id) ?? 1e9) - (pos.get(b.id) ?? 1e9));
      break;
    }
    case 'installed':
      S.installed = ev.installed;
      break;
    case 'library': {
      const items = ev.library.items ?? S.library.items;
      S.library = { ...ev.library, items };
      break;
    }
    case 'badges':
      S.badges = ev.badges;
      break;
    default:
      return;
  }
  draw();
}

// Ligação com o servidor. A reconexão é nossa (não a do navegador): ele desiste de vez em alguns
// casos e não percebe uma conexão morta em silêncio (PC voltou do repouso). O servidor manda `ping`
// a cada 15 s; sem nada por 40 s, a conexão é dada como perdida. Cada conexão nova começa com um
// `snapshot`, que substitui tudo o que a página sabia.
const CONN = { es: null, last: 0, retry: 0, timer: null, ui: null, live: false };
const SILENT_LIMIT = 40000;
const RETRY_DELAYS = [1000, 2000, 3000, 5000, 10000];

function setLive(live) {
  CONN.live = live;
  document.body.classList.toggle('offline', !live);
  $('offline').hidden = live;
  if (live) setConn('ok', 'Conectado');
}

function connect() {
  clearTimeout(CONN.timer);
  CONN.timer = null;
  CONN.es?.close();
  const es = new EventSource('/api/events');
  CONN.es = es;
  CONN.last = Date.now();
  if (!CONN.live) setConn('', CONN.retry ? 'Reconectando…' : 'Conectando…');
  es.onmessage = (m) => {
    if (CONN.es !== es) return;
    CONN.last = Date.now();
    try { onEvent(JSON.parse(m.data)); } catch (e) { console.error(e); }
  };
  es.onerror = () => {
    if (CONN.es === es) lost();
  };
}

function lost() {
  CONN.es?.close();
  CONN.es = null;
  setLive(false);
  const delay = RETRY_DELAYS[Math.min(CONN.retry, RETRY_DELAYS.length - 1)];
  CONN.retry++;
  setConn('down', 'Sem ligação; reconectando…');
  clearTimeout(CONN.timer);
  CONN.timer = setTimeout(connect, delay);
}

// Voltou a rede ou a aba ficou visível: tenta já, sem esperar o próximo intervalo.
function reconnectNow() {
  if (CONN.live && Date.now() - CONN.last < SILENT_LIMIT) return;
  CONN.retry = Math.min(CONN.retry, 1);
  connect();
}

// ---------- ações ----------

function bind() {
  window.addEventListener('hashchange', () => showTab(location.hash.slice(1)));

  $('lib-search').addEventListener('input', (e) => { UI.libSearch = e.target.value; renderLibrary(); });
  $('ps4-search').addEventListener('input', (e) => { UI.ps4Search = e.target.value; renderInstalled(); });
  $('lib-filter').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-filter]');
    if (!b) return;
    setFilter(b.dataset.filter);
    renderLibrary();
  });
  $('now').addEventListener('click', () => {
    setFilter('active');
    if (location.hash !== '#biblioteca') location.hash = 'biblioteca'; else renderLibrary();
  });

  $('lib-list').addEventListener('click', (e) => {
    if (!CONN.live) return;
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.why) toast(b.dataset.why);
    else if (b.dataset.install) install([b.dataset.install]);
    else if (b.dataset.installset) install(JSON.parse(b.dataset.installset));
    else if (b.dataset.act) jobAction(b.dataset.job, b.dataset.act);
  });
  $('lib-all').addEventListener('click', installAll);
  $('lib-scan').addEventListener('click', () => api('POST', '/api/library/scan').catch((e) => toast(e.message, true)));
  $('ps4-scan').addEventListener('click', () => api('POST', '/api/installed/scan').catch((e) => toast(e.message, true)));
  $('queue-clear').addEventListener('click', () => api('POST', '/api/jobs/clear').catch((e) => toast(e.message, true)));

  document.addEventListener('click', (e) => {
    const b = e.target.closest('[data-pick]');
    if (b) pick(b.dataset.pick);
  });
  $('cfg-folder-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const path = $('cfg-folder').value.trim();
    if (!path) return;
    try {
      await api('POST', '/api/library/folders', { path });
      $('cfg-folder').value = '';
      toast('Pasta adicionada; lendo os PKGs.');
    } catch (err) { toast(err.message, true); }
  });
  $('cfg-file-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const path = $('cfg-file').value.trim();
    if (!path) return;
    try {
      const r = await api('POST', '/api/library/files', { paths: [path] });
      for (const x of r.errors) toast(`${baseName(x.path)}: ${x.error}`, true);
      if (r.added.length) { $('cfg-file').value = ''; toast('Arquivo adicionado.'); }
      else if (r.ignored.length) toast('Esse arquivo já está na biblioteca.');
    } catch (err) { toast(err.message, true); }
  });
  $('cfg-ip').addEventListener('input', () => { UI.ipDirty = true; });
  $('cfg-ip-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const st = await api('POST', '/api/settings', { ps4_ip: $('cfg-ip').value });
      S.settings = st;
      UI.ipDirty = false;
      toast('IP do PS4 salvo.');
      testConnection();
    } catch (err) { toast(err.message, true); }
  });
  $('cfg-test').addEventListener('click', testConnection);
  $('cfg-remote').addEventListener('change', async (e) => {
    const on = e.target.checked;
    try {
      S.settings = await api('POST', '/api/settings', { remote_access: on });
    } catch (err) { toast(err.message, true); }
    draw();
  });
  $('tab-config').addEventListener('click', async (e) => {
    const f = e.target.closest('[data-rmfolder]');
    const p = e.target.closest('[data-rmfile]');
    try {
      if (f) await api('POST', '/api/library/folders/remove', { path: f.dataset.rmfolder });
      if (p) await api('POST', '/api/library/files/remove', { paths: [p.dataset.rmfile] });
    } catch (err) { toast(err.message, true); }
  });

  // "há N min" envelhece sozinho.
  setInterval(draw, 30000);

  // Conexão calada demais: perdida.
  setInterval(() => {
    if (CONN.es && Date.now() - CONN.last > SILENT_LIMIT) lost();
  }, 5000);
  window.addEventListener('online', reconnectNow);
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') reconnectNow();
  });
}

bind();
showTab(location.hash.slice(1));
connect();
