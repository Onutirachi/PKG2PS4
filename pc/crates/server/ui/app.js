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
  selected: new Set(), // ids da biblioteca
  libFilter: 'all',
  libSearch: '',
  ps4Search: '',
  sending: false,
  busy: new Set(), // ids da fila com uma ação a caminho do servidor
  ipDirty: false, // o campo do IP tem algo digitado e não salvo
  testing: false,
  test: null, // último resultado de "Testar conexão"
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
  return n.toLocaleString('pt-BR', { maximumFractionDigits: i >= 3 ? 2 : (i ? 1 : 0) }) + ' ' + u[i];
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

function fmtVersion(v) {
  return v ? `v${v}` : '';
}

function baseName(p) {
  return String(p).split(/[\\/]/).pop();
}

function plural(n, one, many) {
  return `${n.toLocaleString('pt-BR')} ${n === 1 ? one : many}`;
}

const ROLE_LABEL = { base: 'Jogo', patch: 'Atualização', dlc: 'DLC', other: 'Outro' };
const ROLE_ORDER = { base: 0, patch: 1, dlc: 2, other: 3 };
const INSTALLED_ROLE = { game: 'base', patch: 'patch', dlc: 'dlc' };

const STATE_LABEL = {
  queued: 'na fila',
  preparing: 'preparando o console',
  sending: 'enviando ao console',
  transferring: 'transferindo',
  installing: 'instalando',
  done: 'concluído',
  failed: 'falhou',
  paused: 'pausado',
  cancelled: 'cancelado',
};
const ACTIVE = new Set(['preparing', 'sending', 'transferring', 'installing']);
const REQUEST_LABEL = { pause: 'pausando…', resume: 'retomando…', cancel: 'cancelando…' };

// Ações de cada estado: [ação, texto]. "Cancelar" de quem já está no console pede confirmação.
const JOB_ACTIONS = {
  queued: [['remove', 'Tirar']],
  preparing: [['cancel', 'Cancelar']],
  sending: [['cancel', 'Cancelar']],
  transferring: [['pause', 'Pausar'], ['cancel', 'Cancelar']],
  installing: [],
  paused: [['resume', 'Retomar'], ['cancel', 'Cancelar']],
  failed: [['retry', 'Tentar de novo'], ['remove', 'Tirar']],
  cancelled: [['retry', 'Tentar de novo'], ['remove', 'Tirar']],
  done: [['remove', 'Tirar']],
};

function badgeHtml(st) {
  if (!st || !st.badge) return '';
  const v = st.installed_version;
  switch (st.badge) {
    case 'new': return '<span class="badge new">Novo</span>';
    case 'installed': return '<span class="badge installed">Instalado</span>';
    case 'update': return `<span class="badge update" title="${v ? 'Instalada: v' + esc(v) : 'Não há atualização instalada'}">Atualiza${v ? ' · instalada v' + esc(v) : ''}</span>`;
    case 'older': return `<span class="badge older" title="O PKG é mais antigo que o instalado">Instalada mais nova${v ? ' (v' + esc(v) + ')' : ''}</span>`;
    case 'base_missing': return '<span class="badge base_missing" title="Instale o jogo base antes">Jogo base ausente</span>';
    default: return '';
  }
}

function coverHtml(src, title) {
  if (src) return `<div class="cover"><img src="${esc(src)}" alt="" loading="lazy"></div>`;
  const words = String(title || '?').replace(/[^\p{L}\p{N} ]/gu, ' ').split(/\s+/).filter(Boolean);
  const ini = (words[0]?.[0] || '?') + (words[1]?.[0] || '');
  return `<div class="cover"><span class="initials">${esc(ini.toUpperCase())}</span></div>`;
}

// Jogo e update dizem a versão (o nome do jogo já está no bloco); DLC diz o nome dela.
function rowName(role, title, version) {
  if (role === 'base' || role === 'patch') return version ? `Versão ${version}` : ROLE_LABEL[role];
  return title;
}

const libIcon = (name) => (name ? `/api/library/icons/${name}.png` : null);

function installedIcon(item) {
  const ref = item.icon_path && S.installed.icons?.[item.icon_path];
  return ref ? `/api/installed/icons/${ref.name}.png` : null;
}

// ---------- informações por Title ID (nome e ícone do jogo) ----------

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

function groupBy(items, keyOf) {
  const groups = new Map();
  for (const it of items) {
    const k = keyOf(it);
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(it);
  }
  return groups;
}

// ---------- Biblioteca ----------

function libMatches(it, q) {
  if (q) {
    const hay = `${it.title || ''} ${it.title_id || ''} ${it.content_id || ''} ${baseName(it.path)}`.toLowerCase();
    if (!hay.includes(q)) return false;
  }
  const b = S.badges[it.id]?.badge;
  switch (UI.libFilter) {
    case 'new': return b === 'new' || b === 'base_missing';
    case 'update': return b === 'update';
    case 'installed': return b === 'installed' || b === 'older';
    default: return true;
  }
}

function selectable(it) {
  return !it.error && !S.badges[it.id]?.job_id;
}

function libRow(it) {
  const st = S.badges[it.id];
  const job = st?.job_id ? S.jobs.find((j) => j.id === st.job_id) : null;
  const can = selectable(it);
  const sel = can && UI.selected.has(it.id);
  const role = it.role || 'other';
  const name = rowName(role, it.title || baseName(it.path), it.version);
  const sub = [baseName(it.path), it.parts > 1 ? `${it.parts} partes` : '', it.required_firmware ? `firmware ${it.required_firmware}+` : '']
    .filter(Boolean).join(' · ');
  const tags = [badgeHtml(st)];
  if (job) {
    const st = job.state === 'queued' ? '' : ` · ${STATE_LABEL[job.state] || job.state}`;
    tags.push(`<span class="badge queued">Na fila${esc(st)}</span>`);
  }
  return `<li class="row${can ? ' pick' : ''}${sel ? ' sel' : ''}" data-id="${esc(it.id)}" title="${esc(it.path)}">
    <input type="checkbox" ${sel ? 'checked' : ''} ${can ? '' : 'disabled'} tabindex="-1">
    <div class="name"><span class="kind ${role}">${esc(ROLE_LABEL[role])}</span><b>${esc(name)}</b>
      <div class="sub">${esc(sub)}</div></div>
    <div class="meta">${role === 'dlc' || role === 'other' ? esc(fmtVersion(it.version)) + '<br>' : ''}${esc(fmtSize(it.size))}</div>
    <div class="tags">${tags.join('')}</div>
  </li>`;
}

function renderLibrary() {
  const lib = S.library;
  const info = titleInfo();
  const q = UI.libSearch.trim().toLowerCase();

  // Seleção: só o que ainda existe e pode ser enviado.
  const byId = new Map(lib.items.map((it) => [it.id, it]));
  for (const id of UI.selected) {
    const it = byId.get(id);
    if (!it || !selectable(it)) UI.selected.delete(id);
  }

  const good = lib.items.filter((it) => !it.error);
  const bad = lib.items.filter((it) => it.error);

  // Situação da varredura.
  let status;
  if (lib.scanning) {
    status = lib.progress ? `Lendo os PKGs… ${lib.progress.done} de ${lib.progress.total}` : 'Procurando PKGs…';
  } else if (lib.scanned_at) {
    status = `${plural(good.length, 'PKG', 'PKGs')} · atualizada ${fmtAgo(lib.scanned_at)}`;
  } else {
    status = '';
  }
  if (!S.installed.scanned_at) status += (status ? ' · ' : '') + 'sem leitura do console ainda (selos aparecem depois)';
  $('lib-status').textContent = status;
  $('lib-scan').disabled = lib.scanning;
  showPickButtons();

  const list = $('lib-list');
  if (!lib.folders.length && !lib.files.length) {
    list.innerHTML = S.dialog
      ? `<div class="empty"><b>Nenhuma pasta cadastrada</b>
        Escolha a pasta com seus PKGs (as subpastas entram junto) ou arquivos soltos.
        <span class="emptyacts"><button class="btn primary" data-pick="folder">Escolher pasta…</button>
        <button class="btn" data-pick="files">Adicionar arquivos…</button></span></div>`
      : `<div class="empty"><b>Nenhuma pasta cadastrada</b>
        Cadastre as pastas com seus PKGs em <a href="#config">Configurações</a>.</div>`;
    renderSelbar(byId);
    return;
  }

  const visible = good.filter((it) => libMatches(it, q));
  const groups = groupBy(visible, (it) => it.title_id || `?${it.id}`);
  const blocks = [...groups.entries()].map(([tid, items]) => {
    const real = tid.startsWith('?') ? null : tid;
    const inf = (real && info.get(real)) || {};
    const title = inf.title || items[0].title || baseName(items[0].path);
    items.sort((a, b) => ROLE_ORDER[a.role] - ROLE_ORDER[b.role] || (a.title || '').localeCompare(b.title || '', 'pt-BR'));
    return { tid: real, title, icon: inf.icon, items };
  });
  blocks.sort((a, b) => a.title.localeCompare(b.title, 'pt-BR', { sensitivity: 'base' }));

  let html = blocks.map((g) => {
    const pickable = g.items.filter(selectable);
    const allSel = pickable.length > 0 && pickable.every((it) => UI.selected.has(it.id));
    return `<article class="game">
      ${coverHtml(g.icon, g.title)}
      <div>
        <div class="game-head"><h3>${esc(g.title)}</h3><span class="tid">${esc(g.tid || '')}</span><span class="spacer"></span>
          ${pickable.length ? `<button class="btn small ghost" data-selgroup="${esc(pickable.map((i) => i.id).join(','))}">${allSel ? 'Desmarcar' : 'Marcar tudo'}</button>` : ''}
        </div>
        <ul class="rows">${g.items.map(libRow).join('')}</ul>
      </div>
    </article>`;
  }).join('');

  if (!blocks.length) {
    html = good.length
      ? '<div class="empty"><b>Nada encontrado</b>Nenhum PKG combina com a busca ou o filtro.</div>'
      : (lib.scanning ? '<div class="empty"><b>Lendo as pastas…</b></div>' : '<div class="empty"><b>Nenhum PKG encontrado</b>As pastas cadastradas não têm arquivos .pkg.</div>');
  }
  if (bad.length) {
    html += `<details class="problems"><summary>${plural(bad.length, 'arquivo com problema', 'arquivos com problema')}</summary>
      <ul class="rows">${bad.map((it) => `<li class="row err" title="${esc(it.path)}"><span></span>
        <div class="name"><b>${esc(baseName(it.path))}</b><div class="sub">${esc(it.error)}</div></div>
        <div class="meta">${esc(fmtSize(it.size))}</div><div></div></li>`).join('')}</ul></details>`;
  }
  list.innerHTML = html;
  renderSelbar(byId);
}

function renderSelbar(byId) {
  const n = UI.selected.size;
  $('lib-selbar').hidden = n === 0;
  if (!n) return;
  let size = 0;
  for (const id of UI.selected) size += byId.get(id)?.size || 0;
  $('lib-seltext').textContent = `${plural(n, 'PKG selecionado', 'PKGs selecionados')} · ${fmtSize(size)}`;
  $('lib-send').disabled = UI.sending;
}

async function sendSelected() {
  const byId = new Map(S.library.items.map((it) => [it.id, it]));
  const paths = [...UI.selected].map((id) => byId.get(id)?.path).filter(Boolean);
  if (!paths.length) return;
  UI.sending = true;
  renderSelbar(byId);
  try {
    const r = await api('POST', '/api/jobs', { paths });
    UI.selected.clear();
    if (r.added.length) toast(`${plural(r.added.length, 'item adicionado', 'itens adicionados')} à fila.`);
    for (const e of r.errors) toast(`${baseName(e.path)}: ${e.error}`, true);
  } catch (e) {
    toast(e.message, true);
  } finally {
    UI.sending = false;
    renderLibrary();
  }
}

// ---------- Fila ----------

function jobRow(j) {
  const role = j.role || 'other';
  const name = rowName(role, j.title, j.version);
  const pct = j.state === 'done' ? 100 : Math.max(0, Math.min(100, j.progress?.percent || 0));
  const cls = j.state === 'done' ? 'done' : j.state === 'failed' ? 'failed' : ACTIVE.has(j.state) ? 'active' : '';
  const bits = [STATE_LABEL[j.state] || j.state];
  if (j.state === 'transferring' || j.state === 'installing' || j.state === 'paused') {
    bits.push(`${pct.toLocaleString('pt-BR', { maximumFractionDigits: 1 })}%`);
  }
  if (j.state === 'transferring' && j.progress?.speed) bits.push(`${fmtSize(j.progress.speed)}/s`);
  if (j.state === 'transferring' && j.progress?.rest_sec) bits.push(`falta ${fmtRest(j.progress.rest_sec)}`);
  const sub = [role === 'dlc' ? fmtVersion(j.version) : '', fmtSize(j.size), baseName(j.path)].filter(Boolean).join(' · ');
  const step = (ACTIVE.has(j.state) || j.state === 'queued' || j.request) && j.step !== STATE_LABEL[j.state] ? j.step : '';
  const detail = j.error || step || '';
  let actions;
  if (j.request) {
    actions = `<span class="pending">${esc(REQUEST_LABEL[j.request] || 'aguardando…')}</span>`;
  } else {
    const busy = UI.busy.has(j.id);
    actions = (JOB_ACTIONS[j.state] || []).map(([act, label]) =>
      `<button class="btn small${act === 'retry' ? ' primary' : ' ghost'}" data-job="${esc(j.id)}" data-act="${act}" ${busy ? 'disabled' : ''}>${label}</button>`).join('');
  }
  return `<li class="row job" title="${esc(j.path)}">
    <div class="name"><span class="kind ${role}">${esc(ROLE_LABEL[role])}</span><b>${esc(name)}</b>
      ${j.base_missing ? '<span class="badge base_missing">Jogo base ausente</span>' : ''}
      <div class="sub">${esc(sub)}</div>
      ${detail ? `<div class="sub" ${j.error ? 'style="color:var(--red)"' : ''}>${esc(detail)}</div>` : ''}</div>
    <div><div class="jobstate ${cls}">${esc(bits.join(' · '))}</div>
      <div class="bar ${cls}"><i style="width:${pct}%"></i></div></div>
    <div class="actions">${actions}</div>
  </li>`;
}

function renderQueue() {
  const jobs = S.jobs;
  const info = titleInfo();
  const pending = jobs.filter((j) => !['done', 'failed', 'cancelled'].includes(j.state)).length;
  const finished = jobs.length - pending;
  $('queue-status').textContent = jobs.length
    ? `${plural(pending, 'item pendente', 'itens pendentes')}${finished ? ` · ${plural(finished, 'terminado', 'terminados')}` : ''}`
    : '';
  $('queue-clear').disabled = finished === 0;

  if (!jobs.length) {
    $('queue-list').innerHTML = '<div class="empty"><b>A fila está vazia</b>Marque PKGs na <a href="#biblioteca">Biblioteca</a> e envie para o PS4.</div>';
    return;
  }
  // Blocos seguidos do mesmo Title ID, na ordem da fila.
  const blocks = [];
  for (const j of jobs) {
    const last = blocks[blocks.length - 1];
    if (last && j.title_id && last.tid === j.title_id) last.jobs.push(j);
    else blocks.push({ tid: j.title_id, jobs: [j] });
  }
  $('queue-list').innerHTML = blocks.map((b) => {
    const inf = (b.tid && info.get(b.tid)) || {};
    const title = inf.title || b.jobs[0].title;
    return `<article class="game">
      ${coverHtml(inf.icon, title)}
      <div><div class="game-head"><h3>${esc(title)}</h3><span class="tid">${esc(b.tid || '')}</span></div>
      <ul class="rows">${b.jobs.map(jobRow).join('')}</ul></div>
    </article>`;
  }).join('');
}

// ---------- No PS4 ----------

function renderInstalled() {
  const inst = S.installed;
  const info = titleInfo();

  const parts = [];
  if (inst.scanning) parts.push('Lendo o console…');
  else if (inst.waiting_queue) parts.push('Leitura do console esperando a fila liberar');
  if (inst.scanned_at) parts.push(`${plural(inst.items.length, 'item', 'itens')} · lido ${fmtAgo(inst.scanned_at)}`);
  $('ps4-status').innerHTML = esc(parts.join(' · ')) + (inst.error ? `${parts.length ? ' · ' : ''}<span class="err">${esc(inst.error)}</span>` : '');
  $('ps4-scan').disabled = inst.scanning;

  const list = $('ps4-list');
  if (!inst.scanned_at) {
    list.innerHTML = `<div class="empty"><b>${inst.scanning ? 'Lendo o console…' : 'O console ainda não foi lido'}</b>
      A lista vem do FTP do GoldHEN (porta 2121). Deixe o PS4 ligado, com o GoldHEN carregado.</div>`;
    return;
  }
  if (!inst.items.length) {
    list.innerHTML = '<div class="empty"><b>Nada instalado</b>Nenhum jogo, update ou DLC foi encontrado no console.</div>';
    return;
  }
  const q = UI.ps4Search.trim().toLowerCase();
  const visible = inst.items.filter((it) => !q || `${it.title || ''} ${it.title_id} ${it.content_id || ''}`.toLowerCase().includes(q));
  const groups = groupBy(visible, (it) => it.title_id);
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
  list.innerHTML = blocks.map((g) => `<article class="game">
    ${coverHtml(g.icon, g.title)}
    <div><div class="game-head"><h3>${esc(g.title)}</h3><span class="tid">${esc(g.tid)}</span></div>
    <ul class="rows">${g.items.map((it) => {
      const role = INSTALLED_ROLE[it.kind] || 'other';
      const name = rowName(role, it.title || it.dlc_label || 'DLC', it.version);
      const sub = it.error || it.content_id || it.pkg_path;
      return `<li class="row${it.error ? ' err' : ''}" title="${esc(it.pkg_path)}"><span></span>
        <div class="name"><span class="kind ${role}">${esc(ROLE_LABEL[role])}</span><b>${esc(name)}</b>
          <div class="sub">${esc(sub)}</div></div>
        <div class="meta">${role === 'dlc' || role === 'other' ? esc(fmtVersion(it.version)) + '<br>' : ''}${esc(fmtSize(it.size))}</div>
        <div class="tags"><span class="badge storage">${it.storage === 'external' ? 'HD externo' : 'Interno'}</span></div>
      </li>`;
    }).join('')}</ul></div>
  </article>`).join('');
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
        <button class="btn small ghost" data-rmfolder="${esc(f.path)}">Remover</button></li>`).join('')
    : '<li class="none">Nenhuma pasta cadastrada.</li>';
  const errs = new Map(lib.items.filter((i) => i.error).map((i) => [i.path, i.error]));
  $('cfg-files').innerHTML = lib.files.length
    ? lib.files.map((p) => `<li><span class="p">${esc(p)}</span>
        ${errs.has(p) ? `<span class="n err">${esc(errs.get(p))}</span>` : ''}
        <button class="btn small ghost" data-rmfile="${esc(p)}">Remover</button></li>`).join('')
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
    // Só a aba visível: o progresso da fila chega a cada segundo.
    ({ biblioteca: renderLibrary, fila: renderQueue, ps4: renderInstalled, config: renderConfig })[UI.tab]();
  });
}

function renderCounts() {
  $('noip').hidden = !CONN.live || !!S.settings.ps4_ip || UI.tab === 'config';
  $('count-biblioteca').textContent = S.library.items.filter((it) => !it.error).length || '';
  $('count-fila').textContent = S.jobs.filter((j) => !['done', 'failed', 'cancelled'].includes(j.state)).length || '';
  $('count-ps4').textContent = S.installed.items.length || '';
}

function showTab(tab) {
  if (!['biblioteca', 'fila', 'ps4', 'config'].includes(tab)) tab = 'biblioteca';
  UI.tab = tab;
  for (const b of document.querySelectorAll('.tabs button')) b.setAttribute('aria-selected', String(b.dataset.tab === tab));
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

// ---------- configurações ----------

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
      if (i >= 0) S.jobs[i] = ev.job; else S.jobs.push(ev.job);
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
  if (live) setConn('ok', 'conectado');
}

function connect() {
  clearTimeout(CONN.timer);
  CONN.timer = null;
  CONN.es?.close();
  const es = new EventSource('/api/events');
  CONN.es = es;
  CONN.last = Date.now();
  if (!CONN.live) setConn('', CONN.retry ? 'reconectando…' : 'conectando…');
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
  setConn('down', 'sem ligação com o servidor; reconectando…');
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
  for (const b of document.querySelectorAll('.tabs button')) {
    b.addEventListener('click', () => { location.hash = b.dataset.tab; });
  }
  window.addEventListener('hashchange', () => showTab(location.hash.slice(1)));

  $('lib-search').addEventListener('input', (e) => { UI.libSearch = e.target.value; renderLibrary(); });
  $('ps4-search').addEventListener('input', (e) => { UI.ps4Search = e.target.value; renderInstalled(); });
  $('lib-filter').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-filter]');
    if (!b) return;
    UI.libFilter = b.dataset.filter;
    for (const x of $('lib-filter').children) x.classList.toggle('on', x === b);
    renderLibrary();
  });

  $('lib-list').addEventListener('click', (e) => {
    const grp = e.target.closest('[data-selgroup]');
    if (grp) {
      const ids = grp.dataset.selgroup.split(',');
      const all = ids.every((id) => UI.selected.has(id));
      for (const id of ids) all ? UI.selected.delete(id) : UI.selected.add(id);
      renderLibrary();
      return;
    }
    const row = e.target.closest('.row.pick');
    if (!row) return;
    const id = row.dataset.id;
    UI.selected.has(id) ? UI.selected.delete(id) : UI.selected.add(id);
    renderLibrary();
  });
  $('lib-send').addEventListener('click', sendSelected);
  $('lib-clearsel').addEventListener('click', () => { UI.selected.clear(); renderLibrary(); });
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

  $('queue-list').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-act]');
    if (b && CONN.live) jobAction(b.dataset.job, b.dataset.act);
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
