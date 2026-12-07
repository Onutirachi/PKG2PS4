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
  tab: 'library',
  libFilter: 'all',
  libSearch: '',
  ps4Search: '',
  sending: new Set(), // caminhos com um "Instalar" a caminho do servidor
  busy: new Set(), // ids da fila com uma ação a caminho do servidor
  picking: false,
  ipDirty: false, // o campo do IP tem algo digitado e não salvo
  testing: false,
  hosts: new Map(), // arquivo de outra edição → Title ID do jogo que o aceita (hostLinks)
  othersOpen: false, // "Outros arquivos" aberto (a lista é redesenhada a cada mudança)
  test: null, // último resultado de "Testar conexão"
  finding: false, // "Procurar PS4" em andamento
  found: null, // consoles da última busca (null: nenhuma busca)
  autoFound: false, // a busca automática (sem IP salvo) já rodou nesta página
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
  return n.toLocaleString(LOCALE, { maximumFractionDigits: i >= 3 ? 1 : 0 }) + ' ' + u[i];
}

function fmtAgo(secs) {
  if (!secs) return '';
  const d = Math.max(0, Date.now() / 1000 - secs);
  if (d < 60) return t('ago.now');
  if (d < 3600) return t('ago.min', { n: Math.floor(d / 60) });
  if (d < 86400) return t('ago.h', { n: Math.floor(d / 3600) });
  return t('ago.date', { date: new Date(secs * 1000).toLocaleDateString(LOCALE) });
}

function fmtRest(sec) {
  if (!sec) return '';
  if (sec < 60) return `${sec} s`;
  const m = Math.floor(sec / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}

const fmtVersion = (v) => (v ? `v${v}` : '');
const fmtPct = (p) => `${p.toLocaleString(LOCALE, { maximumFractionDigits: 1 })}%`;

function baseName(p) {
  return String(p).split(/[\\/]/).pop();
}

// Texto com contagem: a chave tem { one, other } (i18n.js).
const count = (key, n) => t(key, { n });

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

const roleLabel = (role) => t(`role.${role}`);
const ROLE_ORDER = { base: 0, patch: 1, dlc: 2, other: 3 };
const INSTALLED_ROLE = { game: 'base', patch: 'patch', dlc: 'dlc' };
const STATES = ['queued', 'preparing', 'sending', 'transferring', 'installing', 'done', 'failed', 'paused', 'cancelled'];
const stateLabel = (st) => (STATES.includes(st) ? t(`state.${st}`) : st);
const ACTIVE = new Set(['preparing', 'sending', 'transferring', 'installing']);
const FINISHED = new Set(['done', 'failed', 'cancelled']);
const requestLabel = (req) => t(['pause', 'resume', 'cancel'].includes(req) ? `request.${req}` : 'request.other');

// Ícone do conjunto em index.html (<symbol id="i-…">).
const ic = (name) => `<svg class="ic" aria-hidden="true"><use href="#i-${name}"/></svg>`;

// Ações de cada estado: [ação, chave do texto, ícone]. Com ícone, o botão é só o ícone (o texto vai no
// aria-label e na dica); sem ícone, o texto aparece. "Cancelar" de quem já está no console pede
// confirmação; o que ainda espera a vez só sai da lista. Falhou/cancelado: só "Tentar de novo" (a
// limpeza fica no "Limpar falhas" do filtro Instalando).
const JOB_ACTIONS = {
  queued: [['remove', 'act.cancel', 'x']],
  preparing: [['cancel', 'act.cancel', 'x']],
  sending: [['cancel', 'act.cancel', 'x']],
  transferring: [['pause', 'act.pause', 'pause'], ['cancel', 'act.cancel', 'x']],
  installing: [],
  paused: [['resume', 'act.resume', 'play'], ['cancel', 'act.cancel', 'x']],
  failed: [['retry', 'act.retry', null]],
  cancelled: [['retry', 'act.retry', null]],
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

// Nome e ícone do jogo: o jogo base vence, depois o update; o instalado completa o que falta. O nome
// nunca vem de DLC (seria o nome da DLC, não do jogo); o ícone dela serve na falta de outro.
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
    put(it.title_id, rank, rank < 2 ? it.title : null, libIcon(it.icon));
  }
  for (const it of S.installed.items) {
    const rank = { game: 2, patch: 3, dlc: 7 }[it.kind] ?? 7;
    put(it.title_id, rank, rank < 7 ? it.title : null, installedIcon(it));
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

const olderText = (v) => (v ? t('block.olderV', { v }) : t('block.older'));

// Pode ir para a fila? `baseComing`: o jogo base vai no mesmo envio.
// Devolve null (pode) ou o motivo de não poder.
function blockReason(it, baseComing = false) {
  const st = S.badges[it.id];
  switch (st?.badge) {
    case 'installed': return t('block.installed');
    case 'older': return olderText(st.installed_version);
    case 'base_missing': return baseComing ? null : t('block.baseMissing');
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
  // Update já indo para o PS4: outro arquivo da mesma versão ou mais velho (ex.: o "_backport" ao lado
  // do normal) não entra, senão o mesmo update iria duas vezes.
  const going = items.filter((it) => it.role === 'patch' && openJob(jobs.get(it.path)))
    .reduce((v, it) => (!v || cmpVersion(it.version, v) > 0 ? it.version : v), null);
  const patches = free.filter((it) => it.role === 'patch' && !blockReason(it, baseComing)
    && !(going && cmpVersion(it.version, going) <= 0));
  if (patches.length) out.push(patches.reduce((a, b) => (cmpVersion(b.version, a.version) > 0 ? b : a)));
  for (const it of free) {
    if ((it.role === 'dlc' || it.role === 'other') && !blockReason(it, baseComing)) out.push(it);
  }
  return out;
}

const openJob = (j) => (j && !FINISHED.has(j.state) ? j : null);

// ---------- jogo base de outra edição ----------

// Title IDs com jogo base em algum lugar: biblioteca, PS4 ou indo para o PS4 (falho/cancelado não conta).
function titlesWithBase(libItems) {
  return new Set([
    ...libItems.filter((it) => it.role === 'base').map((it) => it.title_id),
    ...S.installed.items.filter((it) => it.kind === 'game').map((it) => it.title_id),
    ...S.jobs.filter((j) => j.role === 'base' && j.state !== 'failed' && j.state !== 'cancelled').map((j) => j.title_id),
  ]);
}

// Jogos que aceitam DLC de outra edição: o PARAM.SFO do jogo lista os Title IDs aceitos
// (SERVICE_ID_ADDCONT_ADD_*, campo `addcont`; ex.: Spider-Man CUSA11995 aceita CUSA11993). Um
// arquivo desses Title IDs sem jogo base próprio entra no grupo do jogo que o aceita.
// byPath: arquivo → Title ID do jogo; byTid: Title ID aceito → Title ID do jogo (aba No PS4).
function hostLinks(libItems) {
  const withBase = titlesWithBase(libItems);
  const byTid = new Map();
  const accept = (game, others) => {
    for (const t of others || []) if (t !== game && !byTid.has(t)) byTid.set(t, game);
  };
  for (const it of S.installed.items) if (it.kind === 'game') accept(it.title_id, it.addcont);
  for (const it of libItems) if (it.title_id && (it.role === 'base' || it.role === 'patch')) accept(it.title_id, it.addcont);
  const byPath = new Map();
  for (const it of libItems) {
    if (!it.title_id || it.role === 'base' || withBase.has(it.title_id) || !byTid.has(it.title_id)) continue;
    byPath.set(it.path, byTid.get(it.title_id));
  }
  return { withBase, byPath, byTid };
}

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

// Arquivo em andares (T057): em cima o que distingue o arquivo dentro do jogo (a versão para jogo e
// atualização, o nome para DLC); embaixo os selos: tipo e depois `tags` (tamanho, firmware…), cada um
// texto ou { text, title, cls }. O nome do arquivo vem depois, na linha `.sub` de quem chama. O tamanho
// vai por último, em amarelo (sizeTag).
function fileLine(role, title, version, tags = []) {
  const byVersion = role === 'base' || role === 'patch';
  const name = (byVersion ? fmtVersion(version) : title) || title;
  const tag = (x) => (typeof x === 'string' ? { text: x } : x);
  return `<div class="line">`
    + (name ? `<b${byVersion && version ? ' class="mono"' : ''}>${esc(name)}</b>` : '')
    + (!byVersion && version ? `<span class="v">${esc(fmtVersion(version))}</span>` : '')
    + `</div><div class="tags"><span class="kind ${role}">${esc(roleLabel(role))}</span>`
    + tags.filter((x) => x && tag(x).text).map(tag)
      .map((x) => `<span class="tag${x.cls ? ` ${x.cls}` : ''}"${x.title ? ` title="${esc(x.title)}"` : ''}>${esc(x.text)}</span>`).join('')
    + '</div>';
}
// Title ID de cada pacote. De outra edição (o grupo é de outro código): outra cor, para se ver de longe.
const tidTag = (tid, group) => (!tid ? null : tid === group || !group
  ? { text: tid, cls: 'tid' }
  : { text: tid, cls: 'tid other', title: t('row.otherEdition', { tid, host: group }) });
// Onde o item está no console: interno e externo em cores próprias.
const storageTag = (storage) => (storage === 'external'
  ? { text: t('ps4.external'), cls: 'store ext' }
  : { text: t('ps4.internal'), cls: 'store int' });
const fwTag = (fw) => (fw ? { text: `FW ${fw}`, title: t('row.fw') } : null);
const sizeTag = (n) => ({ text: fmtSize(n), cls: 'size' });
// DLC só licença: o PKG diz pelo tipo de conteúdo (0x1C, "AL"), não por adivinhação.
const licTag = (it) => (it.license ? { text: t('tag.license'), title: t('tag.licenseTitle'), cls: 'lic' } : null);

// Coluna da situação sem item na fila: só três estados (Instalado, Não instalado, Depois da base).
// "Depois da base" é cinza: na lista principal o jogo base sempre está na biblioteca (sem base em
// lugar nenhum, o arquivo vai para "Outros arquivos"), então não é problema, só ordem.
// Atualização mais nova que a do console conta como não instalada; mais velha, como instalada.
function statusHtml(it) {
  const st = S.badges[it.id];
  const v = st?.installed_version;
  switch (st?.badge) {
    case 'new': return `<span class="st mark none">${esc(t('badge.none'))}</span>`;
    case 'update': return `<span class="st mark none"${v ? ` title="${esc(t('badge.onPs4', { v }))}"` : ''}>${esc(t('badge.none'))}</span>`;
    case 'installed': return `<span class="st mark ok">${esc(t('badge.installed'))}</span>`;
    case 'older': return `<span class="st mark ok" title="${esc(olderText(v))}">${esc(t('badge.installed'))}</span>`;
    case 'base_missing':
      return `<span class="st mark none" title="${esc(t('badge.baseMissingTitle'))}">${esc(t('badge.baseMissing'))}</span>`;
    default: return '';
  }
}

// Estados com porcentagem (no bloco "agora" ela aparece grande, fora do texto).
const hasPct = (j) => j.state === 'transferring' || j.state === 'installing' || j.state === 'paused';

function jobText(j, withPct = true) {
  const bits = [j.request ? requestLabel(j.request) : stateLabel(j.state)];
  const pct = Math.max(0, Math.min(100, j.progress?.percent || 0));
  if (withPct && hasPct(j)) bits.push(fmtPct(pct));
  if (j.state === 'transferring' && j.progress?.speed) bits.push(`${fmtSize(j.progress.speed)}/s`);
  if (j.state === 'transferring' && j.progress?.rest_sec) bits.push(t('rest', { t: fmtRest(j.progress.rest_sec) }));
  return bits.join(' · ');
}

// Embaixo da barra: à esquerda a velocidade (ou o estado, fora da transferência), à direita o que falta.
// A barra já diz que está transferindo; a palavra só aparece nos outros estados.
function xferLeft(j) {
  if (j.request) return requestLabel(j.request);
  if (j.state === 'transferring') return j.progress?.speed ? `${fmtSize(j.progress.speed)}/s` : '';
  if (j.state === 'installing') return t('xfer.installing');
  return stateLabel(j.state);
}
const xferRight = (j) => (j.state === 'transferring' && !j.request && j.progress?.rest_sec ? t('rest', { t: fmtRest(j.progress.rest_sec) }) : '');

function jobPct(j) {
  return Math.max(0, Math.min(100, j.progress?.percent || 0));
}

// O que muda o desenho da linha além do progresso: igual = só atualiza número e barra.
function jobSig(j) {
  return [j.state, j.request, tx(j.error), tx(j.step), j.base_missing, UI.busy.has(j.id)].join('|');
}

function jobStateHtml(j) {
  if (hasPct(j)) {
    return `<div class="xfer${j.state === 'paused' ? ' paused' : ''}">
      <div class="xfer-bar"><div class="prog"><i style="width:${jobPct(j)}%"></i></div><span class="pct" data-jpct>${esc(fmtPct(jobPct(j)))}</span></div>
      <div class="xfer-meta"><span data-jleft>${esc(xferLeft(j))}</span><span data-jright>${esc(xferRight(j))}</span></div></div>`;
  }
  const cls = j.state === 'failed' ? ' bad' : j.state === 'cancelled' ? ' faint' : ACTIVE.has(j.state) ? ' acc' : '';
  return `<div class="st${j.state === 'failed' ? ' mark' : ''}${cls}">${esc(jobText(j))}</div>`;
}

function jobActionsHtml(j) {
  if (j.request) return '';
  const busy = UI.busy.has(j.id);
  return (JOB_ACTIONS[j.state] || []).map(([act, key, icon]) => [act, esc(t(key)), icon]).map(([act, label, icon]) => (icon
    ? `<button class="btn small icon flat" data-job="${esc(j.id)}" data-act="${act}" aria-label="${label}" title="${label}" ${busy ? 'disabled' : ''}>${ic(icon)}</button>`
    : `<button class="btn small" data-job="${esc(j.id)}" data-act="${act}" ${busy ? 'disabled' : ''}>${ic('refresh')}${label}</button>`)).join('');
}

function libRow(it, job) {
  const tags = [tidTag(it.title_id, UI.hosts.get(it.path) || it.title_id), licTag(it), fwTag(it.required_firmware),
    it.parts > 1 ? count('row.parts', it.parts) : '', sizeTag(it.size)];
  let state;
  let actions;
  let detail = '';
  if (job) {
    state = jobStateHtml(job);
    actions = jobActionsHtml(job);
    const step = tx(job.step);
    if (job.error) detail = `<div class="sub err">${esc(tx(job.error))}</div>`;
    else if (job.base_missing && job.state === 'queued') detail = `<div class="sub step">${esc(t('row.noBase'))}</div>`;
    else if (step && (ACTIVE.has(job.state) || job.state === 'queued') && step.toLowerCase() !== stateLabel(job.state).toLowerCase()) {
      detail = `<div class="sub step">${esc(step)}</div>`;
    }
  } else {
    state = statusHtml(it);
    const badge = S.badges[it.id]?.badge;
    const why = blockReason(it);
    const sending = UI.sending.has(it.path);
    actions = badge === 'installed' || badge === 'older' ? ''
      : why
      ? `<button class="btn small icon off" aria-disabled="true" aria-label="${esc(t('act.install'))}" data-why="${esc(why)}" title="${esc(why)}">${ic('install')}</button>`
      : `<button class="btn small icon go" data-install="${esc(it.path)}" aria-label="${esc(t('act.install'))}" title="${esc(t('act.installTitle'))}" ${sending ? 'disabled' : ''}>${ic('install')}</button>`;
  }
  return `<li class="row" title="${esc(it.path)}" data-path="${esc(it.path)}"${job ? ` data-jobrow="${esc(job.id)}" data-sig="${esc(jobSig(job))}"` : ''}>
    <div class="name">${fileLine(it.role || 'other', it.title || baseName(it.path), it.version, tags)}
      <div class="sub">${esc(baseName(it.path))}</div>${detail}</div>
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
      role: j.role || 'other', version: j.version, kind: j.kind, license: j.license,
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
    status = lib.progress ? t('lib.reading', { done: lib.progress.done, total: lib.progress.total }) : t('lib.looking');
  } else if (lib.scanned_at) {
    status = `${count('lib.count', good.length)} · ${t('lib.updated', { ago: fmtAgo(lib.scanned_at) })}`;
  } else {
    status = '';
  }
  if (!S.installed.scanned_at) status += (status ? ' · ' : '') + t('lib.ps4NotRead');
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
      ? `<div class="empty"><b>${esc(t('lib.noFolders'))}</b>
        ${esc(t('lib.noFoldersPick'))}
        <span class="emptyacts"><button class="btn primary" data-pick="folder">${esc(t('lib.pickFolder'))}</button>
        <button class="btn" data-pick="files">${esc(t('lib.add'))}</button></span></div>`
      : `<div class="empty"><b>${esc(t('lib.noFolders'))}</b>
        ${t('lib.noFoldersSettings')}</div>`;
    renderAll([], jobs);
    return;
  }

  // Title IDs sem jogo base em lugar nenhum (biblioteca, PS4 ou indo para o PS4): esses arquivos não
  // têm como ser instalados e vão para "Outros arquivos", fora da lista principal. No filtro
  // Instalando, tudo fica na lista.
  const links = hostLinks(all);
  UI.hosts = links.byPath;
  const baseless = (it) => UI.libFilter !== 'active' && !!it.title_id && !links.withBase.has(it.title_id)
    && !UI.hosts.has(it.path) && !jobs.get(it.path);
  const matched = all.filter((it) => libMatches(it, q, jobs.get(it.path)));
  const visible = matched.filter((it) => !baseless(it));
  const others = matched.filter(baseless);
  const groups = groupBy(visible, (it) => UI.hosts.get(it.path) || it.title_id || `?${it.id}`);
  const queuePos = new Map(S.jobs.map((j, i) => [j.path, i]));
  const blocks = [...groups.entries()].map(([tid, items]) => {
    const real = tid.startsWith('?') ? null : tid;
    const inf = (real && info.get(real)) || {};
    // Sem jogo base nem atualização (só DLC): o nome do grupo é o Title ID, não o nome de uma DLC.
    const named = inf.title || items.find((it) => it.role === 'base' || it.role === 'patch')?.title;
    const title = named || real || items[0].title || baseName(items[0].path);
    items.sort((a, b) => ROLE_ORDER[a.role] - ROLE_ORDER[b.role]
      || (a.role === 'patch' ? cmpVersion(b.version, a.version) : 0)
      || (a.title || '').localeCompare(b.title || '', LOCALE));
    const pos = Math.min(...items.map((it) => queuePos.get(it.path) ?? 1e9));
    return { tid: real, title, nameless: !named && !!real, icon: inf.icon, items, pos };
  });
  // Instalando: na ordem da fila. Os outros filtros: por nome.
  blocks.sort((a, b) => (UI.libFilter === 'active' ? a.pos - b.pos : 0) || a.title.localeCompare(b.title, LOCALE, { sensitivity: 'base' }));

  const toInstall = [];
  let html = blocks.map((g) => {
    const set = installSet(g.items, jobs);
    toInstall.push(...set);
    const iv = g.tid && versions.get(g.tid);
    const size = set.reduce((n, it) => n + (it.size || 0), 0);
    const live = g.items.some((it) => { const j = jobs.get(it.path); return j && (ACTIVE.has(j.state) || j.state === 'paused'); });
    const onPs4 = iv ? (iv.version ? t('lib.onPs4', { v: fmtVersion(iv.version) }) : t('lib.installedOnPs4')) : '';
    const label = [g.nameless ? t('lib.nameless') : g.tid, onPs4, count('lib.packages', g.items.length), fmtSize(g.items.reduce((n, it) => n + (it.size || 0), 0))].filter(Boolean);
    return `<article class="game${live ? ' live' : ''}">
      ${coverHtml(g.icon, g.title)}
      <div class="game-body">
        <div class="game-head"><h3>${esc(g.title)}</h3>
          <span class="spacer"></span>
          ${set.length > 1 ? `<button class="btn small" data-installset="${esc(JSON.stringify(set.map((it) => it.path)))}"
            title="${esc(`${count('lib.count', set.length)} · ${fmtSize(size)}`)}">${ic('install')}${esc(count('act.installN', set.length))}</button>` : ''}
        </div>
        <div class="label">${esc(label.join(' · '))}</div>
        <ul class="rows">${g.items.map((it) => libRow(it, jobs.get(it.path))).join('')}</ul>
      </div>
    </article>`;
  }).join('');

  if (!blocks.length && !others.length) {
    const empty = (b, hint = '') => `<div class="empty"><b>${esc(t(b))}</b>${hint ? esc(t(hint)) : ''}</div>`;
    if (UI.libFilter === 'active' && !q) html = empty('lib.nothingActive', 'lib.nothingActiveHint');
    else if (good.length) html = empty('lib.nothingFound', 'lib.nothingFoundHint');
    else html = lib.scanning ? empty('lib.readingFolders') : empty('lib.noPkgs', 'lib.noPkgsHint');
  }
  // Outros arquivos: sem jogo base em lugar nenhum e os que não deu para ler.
  if ((others.length || bad.length) && UI.libFilter !== 'active') {
    others.sort((a, b) => (a.title_id || '').localeCompare(b.title_id || '') || ROLE_ORDER[a.role] - ROLE_ORDER[b.role]
      || (a.title || '').localeCompare(b.title || '', LOCALE));
    const n = others.length + bad.length;
    html += `<details class="others"${UI.othersOpen ? ' open' : ''}><summary>${esc(t('lib.others'))} <span class="count">${n}</span>
        <span class="why">${esc(t('lib.othersWhy'))}</span></summary>
      <ul class="rows">${others.map((it) => `<li class="row simple" title="${esc(it.path)}">
          <div class="name">${fileLine(it.role || 'other', it.title || baseName(it.path), it.version, [it.title_id, licTag(it), fwTag(it.required_firmware), sizeTag(it.size)])}
            <div class="sub">${esc(baseName(it.path))}</div></div>
          <div class="st mark warn" title="${esc(t('lib.othersTitle', { tid: it.title_id }))}">${esc(t('lib.baseNotFound'))}</div></li>`).join('')}
        ${bad.map((it) => `<li class="row simple" title="${esc(it.path)}">
          <div class="name"><div class="line"><b>${esc(baseName(it.path))}</b></div>
            <div class="tags"><span class="tag size">${esc(fmtSize(it.size))}</span></div><div class="sub err">${esc(tx(it.error))}</div></div>
          <div class="st mark bad">${esc(t('lib.unreadable'))}</div></li>`).join('')}</ul></details>`;
  }
  list.innerHTML = html;
  // O redesenho não apaga o realce do "Instalar tudo" do jogo que está sob o mouse.
  const hov = list.querySelector('[data-installset]:hover, [data-installset]:focus-visible');
  if (hov) markSet(hov, true);
  renderAll(toInstall, jobs);
}

// Mouse (ou foco) no "Instalar tudo" de um jogo: realça os arquivos que ele manda e apaga os outros.
function markSet(btn, on) {
  const game = btn.closest('.game');
  if (!game) return;
  const paths = new Set(JSON.parse(btn.dataset.installset));
  game.classList.toggle('picking', on);
  for (const row of game.querySelectorAll('.row')) row.classList.toggle('pick', on && paths.has(row.dataset.path));
}

// "Instalar tudo" do topo: o que estiver filtrado.
function renderAll(items) {
  UI.allPaths = items.map((it) => it.path);
  const size = items.reduce((n, it) => n + (it.size || 0), 0);
  // A contagem vai no rótulo ("Instalar os 20"), para não se confundir com o "Instalar os 2" de um jogo.
  $('lib-alltext').textContent = items.length ? fmtSize(size) : '';
  $('lib-all-label').textContent = items.length ? count('act.installN', items.length) : t('act.installAll');
  UI.allWhat = `${count('lib.count', items.length)} · ${fmtSize(size)}`;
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
    if (n) toast(what || (n === 1 ? t('toast.sentOne') : count('toast.sentMany', n)));
    else if (r.ignored.length) toast(t(r.ignored.length === 1 ? 'toast.alreadyOne' : 'toast.alreadyMany'));
    for (const e of r.errors) toast(`${baseName(e.path)}: ${tx(e.error)}`, true);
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
  if (paths.length > 1 && !confirm(t('confirm.installAll', { what: UI.allWhat }))) return;
  install(paths, count('toast.sentMany', paths.length));
}

// ---------- O que está indo para o PS4 (faixa no pé da página) ----------

const nowText = (j) => (hasPct(j) ? [xferLeft(j), xferRight(j)].filter(Boolean).join(' · ') : jobText(j));

function renderNow() {
  const open = S.jobs.filter((j) => !FINISHED.has(j.state));
  const failed = [...jobsByPath().values()].filter((j) => j.state === 'failed').length;
  $('count-active').textContent = open.length || '';
  const el = $('now');
  document.body.classList.toggle('has-now', !!(open.length || failed));
  if (!open.length && !failed) { el.hidden = true; el.dataset.job = ''; return; }
  el.hidden = false;
  const cur = open.find((j) => ACTIVE.has(j.state)) || open.find((j) => j.state === 'paused');
  const info = titleInfo();
  const waiting = open.filter((j) => j !== cur).length;
  const bits = [];
  if (waiting) bits.push(count('now.waiting', waiting));
  if (failed) bits.push(count('now.failed', failed));
  const more = bits.length ? `<span class="more">${esc(bits.join(' · '))}</span>` : '';
  if (cur) {
    const inf = info.get(cur.title_id) || {};
    const what = [roleLabel(cur.role || 'other'), cur.role === 'dlc' ? cur.title : fmtVersion(cur.version)].filter(Boolean).join(' ');
    el.innerHTML = `<div class="prog${cur.state === 'paused' ? ' paused' : ''}"><i style="width:${jobPct(cur)}%"></i></div>
      ${coverHtml(inf.icon, inf.title || cur.title)}
      <span class="what"><span class="t">${esc(inf.title || cur.title || baseName(cur.path))}</span>
        <span class="s">${esc(what)}</span></span>
      <span class="state"><span class="s" data-nowtext>${esc(nowText(cur))}</span>${more}</span>
      ${hasPct(cur) ? `<span class="pct" data-nowpct>${esc(fmtPct(jobPct(cur)))}</span>` : '<span class="pct"></span>'}`;
  } else {
    el.innerHTML = `<span class="what"><span class="t${failed ? ' fail' : ''}">${esc(bits.join(' · '))}</span></span><span class="pct"></span>`;
  }
  el.dataset.job = cur?.id || '';
}

// ---------- No PS4 ----------

function renderInstalled() {
  const inst = S.installed;
  const info = titleInfo();

  const parts = [];
  if (inst.scanning) parts.push(t('ps4.reading'));
  else if (inst.waiting_queue) parts.push(t('ps4.waiting'));
  if (inst.scanned_at) parts.push(`${count('ps4.count', inst.items.length)} · ${t('ps4.read', { ago: fmtAgo(inst.scanned_at) })}`);
  $('ps4-status').textContent = parts.join(' · ');
  // Falha na leitura: aviso em faixa, com a frase de cima dizendo de quando é a lista e o erro técnico
  // embaixo, menor (antes era um texto vermelho comprido no cabeçalho).
  const err = $('ps4-err');
  err.hidden = !inst.error || inst.scanning;
  if (inst.error) {
    const head = inst.scanned_at ? t('ps4.errStale', { ago: fmtAgo(inst.scanned_at) }) : t('ps4.err');
    err.innerHTML = `<div><div>${esc(head)}</div><div class="detail">${esc(tx(inst.error))}</div></div>`;
  }
  $('ps4-scan').disabled = inst.scanning;
  $('ps4-scan').classList.toggle('busy', inst.scanning);

  const list = $('ps4-list');
  if (!inst.scanned_at) {
    list.innerHTML = `<div class="empty"><b>${esc(t(inst.scanning ? 'ps4.reading' : 'ps4.notRead'))}</b>
      ${esc(t('ps4.notReadHint'))}</div>`;
    return;
  }
  if (!inst.items.length) {
    list.innerHTML = `<div class="empty"><b>${esc(t('ps4.empty'))}</b>${esc(t('ps4.emptyHint'))}</div>`;
    return;
  }
  const q = UI.ps4Search.trim().toLowerCase();
  const visible = inst.items.filter((it) => !q || `${it.title || ''} ${it.title_id} ${it.content_id || ''}`.toLowerCase().includes(q));
  const hostOf = hostLinks(S.library.items.filter((it) => !it.error)).byTid;
  const gameTids = new Set(inst.items.filter((it) => it.kind === 'game').map((it) => it.title_id));
  const groupTid = (it) => (!gameTids.has(it.title_id) && hostOf.get(it.title_id)) || it.title_id;
  const groups = groupBy(visible, groupTid);
  const versions = installedVersions();
  // DLC só licença no console não tem PKG para dar o nome: usa o do PKG da biblioteca, se houver.
  const libTitle = new Map(S.library.items.filter((it) => it.content_id && it.title).map((it) => [it.content_id, it.title]));
  const blocks = [...groups.entries()].map(([tid, items]) => {
    const inf = info.get(tid) || {};
    items.sort((a, b) => ROLE_ORDER[INSTALLED_ROLE[a.kind]] - ROLE_ORDER[INSTALLED_ROLE[b.kind]] || (a.title || '').localeCompare(b.title || '', LOCALE));
    const game = items.find((i) => i.kind === 'game');
    return { tid, title: game?.title || inf.title || tid, icon: (game && installedIcon(game)) || inf.icon, items };
  });
  blocks.sort((a, b) => a.title.localeCompare(b.title, LOCALE, { sensitivity: 'base' }));
  if (!blocks.length) {
    list.innerHTML = `<div class="empty"><b>${esc(t('lib.nothingFound'))}</b>${esc(t('ps4.nothingFoundHint'))}</div>`;
    return;
  }
  list.innerHTML = blocks.map((g) => {
    const iv = versions.get(g.tid);
    const label = [g.tid, iv?.version ? fmtVersion(iv.version) : '', count('lib.packages', g.items.length), fmtSize(g.items.reduce((n, it) => n + (it.size || 0), 0))].filter(Boolean);
    return `<article class="game">
    ${coverHtml(g.icon, g.title)}
    <div class="game-body"><div class="game-head"><h3>${esc(g.title)}</h3></div>
    <div class="label">${esc(label.join(' · '))}</div>
    <ul class="rows">${g.items.map((it) => {
      const role = INSTALLED_ROLE[it.kind] || 'other';
      const sub = tx(it.error) || it.content_id || it.pkg_path;
      // Só licença: vem do índice de licenças do console (`/user/license/…idx#RÓTULO`), sem tamanho.
      const lic = it.pkg_path.startsWith('/user/license/');
      const tags = [tidTag(it.title_id, g.tid), storageTag(it.storage), lic ? licTag({ license: true }) : sizeTag(it.size)];
      const name = it.title || libTitle.get(it.content_id) || it.dlc_label || 'DLC';
      return `<li class="row bare${it.error ? ' err' : ''}" title="${esc(it.pkg_path)}">
        <div class="name">${fileLine(role, name, it.version, tags)}
          <div class="sub">${esc(sub)}</div></div>
      </li>`;
    }).join('')}</ul></div>
  </article>`;
  }).join('');
}

// Espaço no console (lido pelo payload; sem ele, fica o da última leitura). Como o Windows mostra
// as unidades: ícone, nome, barra e "X livres de Y" embaixo, interno em cima. No pé do menu lateral;
// em tela estreita (o menu vira faixa no topo) fica embaixo dos três botões, recolhido numa linha com o
// livre de cada um; tocar abre (e a escolha fica guardada no navegador).
function renderStorage(st) {
  const vols = [['int', st?.internal], ['ext', st?.external]].filter(([, v]) => v && v.total);
  const html = vols.map(([k, v]) => {
    const used = Math.max(0, Math.min(100, 100 - (v.free / v.total) * 100));
    return `<div class="vol ${k}">
      <svg class="ic" aria-hidden="true"><use href="#${k === 'ext' ? 'i-drive-ext' : 'i-drive'}"/></svg>
      <div class="vol-body">
        <div class="vol-name">${esc(t(k === 'ext' ? 'ps4.external' : 'ps4.internal'))}</div>
        <div class="prog${used >= 90 ? ' full' : ''}" role="img" aria-label="${esc(t('ps4.used', { pct: fmtPct(used) }))}"><i style="width:${used}%"></i></div>
        <div class="n">${esc(t('ps4.free', { free: fmtSize(v.free), total: fmtSize(v.total) }))}</div>
      </div>
    </div>`;
  }).join('');
  $('storage-box').hidden = !vols.length;
  const el = $('side-storage');
  if (el.dataset.html !== html) { el.innerHTML = html; el.dataset.html = html; }
  $('storage-sum').textContent = t('storage.sum', { free: vols.map(([, v]) => fmtSize(v.free)).join(' · ') });
}

const STORAGE_OPEN_KEY = 'pkg2ps4.storageOpen';
function setStorageOpen(open, remember) {
  $('storage-box').classList.toggle('open', open);
  $('storage-toggle').setAttribute('aria-expanded', String(open));
  if (remember) try { localStorage.setItem(STORAGE_OPEN_KEY, open ? '1' : ''); } catch { /* sem localStorage */ }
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
  toast(t(kind === 'folder' ? 'toast.pickFolder' : 'toast.pickFiles'));
  try {
    const r = await api('POST', '/api/library/pick', { kind, lang: LANG });
    if (r.cancelled) return;
    for (const x of r.errors) toast(`${baseName(x.path)}: ${tx(x.error)}`, true);
    const n = r.added.length;
    if (kind === 'folder') {
      if (n) toast(t('toast.folderAdded'));
      else if (r.ignored.length) toast(t('toast.folderKnown'));
    } else {
      if (n) toast(count('toast.filesAdded', n));
      if (r.ignored.length) toast(count('toast.filesKnown', r.ignored.length));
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
  $('cfg-test').textContent = t(UI.testing ? 'cfg.testing' : 'cfg.test');
  const checks = $('cfg-checks');
  if (UI.testing) {
    checks.hidden = false;
    checks.innerHTML = `<li class="wait">${esc(t('cfg.testWait'))}</li>`;
  } else if (UI.test) {
    const r = UI.test;
    checks.hidden = false;
    checks.innerHTML = [['Console', r.console], ['Payload', r.payload], ['FTP', r.ftp]]
      .map(([name, c]) => `<li class="${esc(c.status)}"><span class="ic">${CHECK_ICON[c.status] || ''}</span>
        <b>${name}</b><span class="t">${esc(tx(c.text))}</span></li>`).join('')
      + (r.ip !== st.ps4_ip ? `<li class="wait">${esc(st.ps4_ip ? t('cfg.testedOn', { ip: r.ip, saved: st.ps4_ip }) : t('cfg.testedUnsaved', { ip: r.ip }))}</li>` : '');
  } else {
    checks.hidden = true;
  }
  renderFound();
  $('cfg-remote').checked = st.remote_access;
  $('cfg-lang').value = langChoice();
  const lan = $('cfg-lanurl');
  lan.hidden = !st.remote_access;
  lan.innerHTML = st.lan_url
    ? `${esc(t('cfg.lanOpen'))} <a href="${esc(st.lan_url)}">${esc(st.lan_url)}</a>`
    : esc(t('cfg.lanNone'));

  const lib = S.library;
  $('cfg-folders').innerHTML = lib.folders.length
    ? lib.folders.map((f) => `<li><span class="p">${esc(f.path)}</span>
        <span class="n${f.error ? ' err' : ''}">${f.error ? esc(tx(f.error)) : f.count == null ? '' : esc(count('lib.count', f.count))}</span>
        <button class="btn small icon flat" data-rmfolder="${esc(f.path)}" aria-label="${esc(t('cfg.rmFolder'))}" title="${esc(t('cfg.rmTitle'))}">${ic('trash')}</button></li>`).join('')
    : `<li class="none">${esc(t('cfg.noFolders'))}</li>`;
  const errs = new Map(lib.items.filter((i) => i.error).map((i) => [i.path, i.error]));
  $('cfg-files').innerHTML = lib.files.length
    ? lib.files.map((p) => `<li><span class="p">${esc(p)}</span>
        ${errs.has(p) ? `<span class="n err">${esc(tx(errs.get(p)))}</span>` : ''}
        <button class="btn small icon flat" data-rmfile="${esc(p)}" aria-label="${esc(t('cfg.rmFile'))}" title="${esc(t('cfg.rmTitle'))}">${ic('trash')}</button></li>`).join('')
    : `<li class="none">${esc(t('cfg.noFiles'))}</li>`;
}

// ---------- descoberta do PS4 (T054) ----------

function consoleState(f) {
  return t(f.standby ? 'find.standby' : 'find.on');
}

function renderFound() {
  const btn = $('cfg-find');
  btn.disabled = UI.finding;
  btn.querySelector('.txt').textContent = t(UI.finding ? 'find.finding' : 'find.button');
  const list = $('cfg-found');
  if (UI.finding) {
    list.hidden = false;
    list.innerHTML = `<li class="none">${esc(t('find.wait'))}</li>`;
    return;
  }
  if (!UI.found) {
    list.hidden = true;
    return;
  }
  list.hidden = false;
  const saved = S.settings.ps4_ip;
  list.innerHTML = UI.found.length
    ? UI.found.map((f) => `<li><span class="p"><b>${esc(f.host_name || 'PS4')}</b> ${esc(f.ip)}</span>
        ${f.firmware ? `<span class="tag">FW ${esc(f.firmware)}</span>` : ''}
        <span class="n${f.standby ? ' rest' : ''}">${esc(consoleState(f))}</span>
        ${f.ip === saved
          ? `<span class="n used">${esc(t('find.inUse'))}</span>`
          : `<button class="btn small" data-use="${esc(f.ip)}">${esc(t('find.use'))}</button>`}</li>`).join('')
    : `<li class="none">${esc(t('find.none'))}</li>`;
}

async function findConsoles() {
  if (UI.finding) return;
  UI.finding = true;
  draw();
  try {
    UI.found = (await api('POST', '/api/discover')).consoles;
  } catch (e) {
    toast(e.message, true);
  } finally {
    UI.finding = false;
    draw();
  }
}

async function useConsole(ip) {
  const f = (UI.found || []).find((x) => x.ip === ip);
  if (!f) return;
  try {
    S.settings = await api('POST', '/api/settings', { ps4_ip: f.ip, host_id: f.host_id, host_name: f.host_name });
    UI.ipDirty = false;
    $('cfg-ip').value = f.ip;
    toast(t('toast.consoleChosen', { name: f.host_name || 'PS4', ip: f.ip }));
    draw();
    if (UI.tab === 'settings') testConnection();
  } catch (e) { toast(e.message, true); }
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
    ({ library: renderLibrary, ps4: renderInstalled, settings: renderConfig })[UI.tab]();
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
    if (t) t.textContent = nowText(j);
    if (pct) pct.textContent = fmtPct(jobPct(j));
    if (bar) bar.style.width = `${jobPct(j)}%`;
  }
  if (UI.tab !== 'library') return true;
  const row = document.querySelector(`[data-jobrow="${CSS.escape(j.id)}"]`);
  if (!row) return true; // fora da busca ou do filtro
  if (row.dataset.sig !== jobSig(j)) return false;
  const set = (sel, text) => { const el = row.querySelector(sel); if (el) el.textContent = text; };
  set('[data-jpct]', fmtPct(jobPct(j)));
  set('[data-jleft]', xferLeft(j));
  set('[data-jright]', xferRight(j));
  const bar = row.querySelector('.prog > i');
  if (bar) bar.style.width = `${jobPct(j)}%`;
  return true;
}

function renderCounts() {
  const noip = $('noip');
  noip.hidden = !CONN.live || !!S.settings.ps4_ip || UI.tab === 'settings' || DEMO.on;
  if (!noip.hidden) {
    // Sem IP salvo: a busca automática mostra o que achou (um console: botão para usar).
    const found = UI.found || [];
    const html = found.length === 1
      ? `${esc(t('bar.foundOne', { name: found[0].host_name || 'PS4', ip: found[0].ip }))}
         <button class="btn small" data-use="${esc(found[0].ip)}">${esc(t('find.use'))}</button>`
      : found.length > 1 ? t('bar.foundMany', { n: found.length }) : t('bar.noip');
    if (noip.dataset.html !== html) { noip.innerHTML = html; noip.dataset.html = html; }
  }
  $('demo').hidden = !DEMO.on;
  $('count-library').textContent = S.library.items.filter((it) => !it.error).length || '';
  $('count-ps4').textContent = S.installed.items.length || '';
  renderStorage(S.installed.storage);
  $('side-ip').textContent = S.settings.ps4_ip ? t('side.ip', { ip: S.settings.ps4_ip }) : t('side.noip');
}

function setFilter(f) {
  UI.libFilter = f;
  for (const x of $('lib-filter').children) x.classList.toggle('on', x.dataset.filter === f);
}

// Endereços antigos, em português (e o da aba Fila, que virou o filtro Instalando).
const OLD_HASH = { biblioteca: 'library', config: 'settings', fila: 'installing', instalando: 'installing' };

function showTab(tab) {
  if (OLD_HASH[tab]) {
    history.replaceState(null, '', `${location.pathname}${location.search}#${OLD_HASH[tab]}`);
    tab = OLD_HASH[tab];
  }
  if (tab === 'installing') {
    setFilter('active');
    tab = 'library';
  }
  if (!['library', 'ps4', 'settings'].includes(tab)) tab = 'library';
  UI.tab = tab;
  for (const a of document.querySelectorAll('.nav a')) {
    if (a.dataset.tab === tab) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  }
  for (const s of document.querySelectorAll('.tab')) s.hidden = s.id !== `tab-${tab}`;
  draw();
}

// ---------- modo demonstração (?demo) ----------

// Simula envios só nesta página, sem tocar no console: para ver estados, progresso e ações. Os envios
// de verdade do servidor não aparecem nesse modo, e nada é mandado.
const DEMO = { on: new URLSearchParams(location.search).has('demo'), jobs: [], badges: {}, seq: 0 };
const DEMO_SPEED = 31 * 1024 * 1024;

function demoSync(r) {
  S.jobs = DEMO.jobs;
  draw();
  return r;
}

function demoReset(j) {
  Object.assign(j, { state: 'queued', progress: null, error: null, task_id: null, t: 0, updated_at: Date.now() / 1000 });
  DEMO.jobs = DEMO.jobs.filter((x) => x !== j).concat(j);
}

function demoApi(method, url, body) {
  if (method === 'POST' && url === '/api/jobs') {
    const r = { added: [], retried: [], ignored: [], errors: [] };
    for (const path of body.paths) {
      const old = DEMO.jobs.find((j) => j.path === path && j.state !== 'done');
      if (old && !FINISHED.has(old.state)) { r.ignored.push(path); continue; }
      if (old) { demoReset(old); r.retried.push(path); continue; }
      const it = S.library.items.find((i) => i.path === path) || {};
      DEMO.seq++;
      DEMO.jobs.push({
        id: `demo-${DEMO.seq}`, n: DEMO.seq, path, title: it.title, title_id: it.title_id, role: it.role,
        version: it.version, kind: it.kind, license: it.license, size: it.size || 1e9, state: 'queued', progress: null, t: 0,
        updated_at: Date.now() / 1000,
      });
      r.added.push(path);
    }
    return demoSync(r);
  }
  if (method === 'POST' && url === '/api/jobs/clear') {
    DEMO.jobs = DEMO.jobs.filter((j) => !FINISHED.has(j.state));
    return demoSync({});
  }
  const m = url.match(/^\/api\/jobs\/([^/]+)(?:\/(\w+))?$/);
  const j = m && DEMO.jobs.find((x) => x.id === decodeURIComponent(m[1]));
  if (!j) throw new Error(t('demo.only'));
  if (method === 'DELETE') DEMO.jobs = DEMO.jobs.filter((x) => x !== j);
  else if (m[2] === 'pause') j.state = 'paused';
  else if (m[2] === 'resume') j.state = 'transferring';
  else if (m[2] === 'cancel') j.state = 'cancelled';
  else if (m[2] === 'retry') demoReset(j);
  return demoSync({});
}

// Meio segundo de simulação: um envio por vez, como o servidor. O 2º, o 5º… falham a 35%.
function demoTick() {
  let j = DEMO.jobs.find((x) => ACTIVE.has(x.state));
  if (!j) {
    j = DEMO.jobs.find((x) => x.state === 'queued');
    if (!j) return;
    j.state = 'preparing';
    j.t = 0;
    demoSync();
    return;
  }
  j.t += 0.5;
  const sig = jobSig(j);
  if (j.state === 'preparing' && j.t >= 1.5) j.state = 'sending';
  else if (j.state === 'sending' && j.t >= 3) {
    j.state = 'transferring';
    j.task_id = 1;
    j.progress = { percent: 0 };
  } else if (j.state === 'transferring') {
    const p = Math.min(100, j.progress.percent + 100 / 40);
    const speed = DEMO_SPEED * (0.85 + Math.random() * 0.3);
    j.progress = { percent: p, speed, rest_sec: Math.round((j.size * (100 - p)) / 100 / speed) };
    if (j.n % 3 === 2 && p >= 35) {
      j.state = 'failed';
      j.error = { pt: STRINGS['pt-BR']['demo.refused'], en: STRINGS.en['demo.refused'] };
    } else if (p >= 100) {
      j.state = 'installing';
      j.progress = { percent: 0 };
    }
  } else if (j.state === 'installing') {
    j.progress = { percent: Math.min(100, j.progress.percent + 10) };
    if (j.progress.percent >= 100) {
      j.state = 'done';
      const it = S.library.items.find((i) => i.path === j.path);
      if (it) DEMO.badges[it.id] = { badge: 'installed', installed_version: j.version };
      Object.assign(S.badges, DEMO.badges);
    }
  }
  j.updated_at = Date.now() / 1000;
  if (jobSig(j) === sig && patchJob(j)) return;
  demoSync();
}

// ---------- servidor ----------

async function api(method, url, body) {
  if (DEMO.on && url.startsWith('/api/jobs')) return demoApi(method, url, body);
  const r = await fetch(url, {
    method,
    headers: body ? { 'Content-Type': 'application/json' } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { /* corpo não é JSON */ }
  if (!r.ok) throw new Error(tx(data?.error) || t('error.http', { status: r.status }));
  return data;
}

function toast(msg, err = false) {
  const el = document.createElement('div');
  el.className = `toast${err ? ' err' : ''}`;
  el.textContent = msg;
  $('toasts').append(el);
  setTimeout(() => el.remove(), err ? 8000 : 4000);
}

function setConn(cls, key) {
  const c = $('conn');
  c.className = `conn ${cls}`;
  c.querySelector('.txt').textContent = t(key);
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
      && !confirm(t('confirm.cancel', { title: j.title }))) {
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
      S.jobs = DEMO.on ? DEMO.jobs : ev.jobs;
      S.installed = ev.installed;
      S.library = ev.library;
      S.badges = { ...ev.badges, ...DEMO.badges };
      S.settings = ev.settings;
      S.dialog = !!ev.dialog;
      // Sem IP salvo: procura o console sozinho, uma vez por página.
      if (!S.settings.ps4_ip && !UI.autoFound && !DEMO.on) {
        UI.autoFound = true;
        findConsoles();
      }
      break;
    case 'settings':
      S.settings = ev.settings;
      break;
    case 'job': {
      if (DEMO.on) return; // na demonstração, os envios são só os simulados
      const i = S.jobs.findIndex((j) => j.id === ev.job.id);
      const old = i >= 0 ? S.jobs[i] : null;
      if (i >= 0) S.jobs[i] = ev.job; else S.jobs.push(ev.job);
      if (old && jobSig(old) === jobSig(ev.job) && patchJob(ev.job)) return;
      break;
    }
    case 'removed':
      if (DEMO.on) return;
      S.jobs = S.jobs.filter((j) => j.id !== ev.id);
      break;
    case 'order': {
      if (DEMO.on) return;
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
      S.badges = { ...ev.badges, ...DEMO.badges };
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
  if (live) setConn('ok', 'conn.ok');
}

function connect() {
  clearTimeout(CONN.timer);
  CONN.timer = null;
  CONN.es?.close();
  const es = new EventSource('/api/events');
  CONN.es = es;
  CONN.last = Date.now();
  if (!CONN.live) setConn('', CONN.retry ? 'conn.reconnecting' : 'conn.connecting');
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
  setConn('down', 'conn.down');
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
  try { setStorageOpen(localStorage.getItem(STORAGE_OPEN_KEY) === '1', false); } catch { /* sem localStorage */ }
  $('storage-toggle').addEventListener('click', () => setStorageOpen(!$('storage-box').classList.contains('open'), true));
  $('lib-filter').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-filter]');
    if (!b) return;
    setFilter(b.dataset.filter);
    renderLibrary();
  });
  $('now').addEventListener('click', () => {
    setFilter('active');
    if (location.hash !== '#library') location.hash = 'library'; else renderLibrary();
  });

  // "Outros arquivos" continua aberto (ou fechado) quando a lista é redesenhada.
  $('lib-list').addEventListener('toggle', (e) => {
    if (e.target.matches('details.others')) UI.othersOpen = e.target.open;
  }, true);
  for (const [ev, on] of [['mouseover', true], ['mouseout', false], ['focusin', true], ['focusout', false]]) {
    $('lib-list').addEventListener(ev, (e) => {
      const b = e.target.closest('[data-installset]');
      if (b && !(e.relatedTarget && b.contains(e.relatedTarget))) markSet(b, on);
    });
  }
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
      toast(t('toast.folderAdded'));
    } catch (err) { toast(err.message, true); }
  });
  $('cfg-file-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const path = $('cfg-file').value.trim();
    if (!path) return;
    try {
      const r = await api('POST', '/api/library/files', { paths: [path] });
      for (const x of r.errors) toast(`${baseName(x.path)}: ${tx(x.error)}`, true);
      if (r.added.length) { $('cfg-file').value = ''; toast(t('toast.fileAdded')); }
      else if (r.ignored.length) toast(t('toast.fileKnown'));
    } catch (err) { toast(err.message, true); }
  });
  $('cfg-ip').addEventListener('input', () => { UI.ipDirty = true; });
  $('cfg-ip-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const st = await api('POST', '/api/settings', { ps4_ip: $('cfg-ip').value });
      S.settings = st;
      UI.ipDirty = false;
      toast(t('toast.ipSaved'));
      testConnection();
    } catch (err) { toast(err.message, true); }
  });
  $('cfg-test').addEventListener('click', testConnection);
  $('cfg-find').addEventListener('click', findConsoles);
  document.addEventListener('click', (e) => {
    const b = e.target.closest('[data-use]');
    if (b) useConsole(b.dataset.use);
  });
  $('cfg-lang').addEventListener('change', (e) => setLang(e.target.value));
  $('cfg-remote').addEventListener('change', async (e) => {
    const on = e.target.checked;
    try {
      S.settings = await api('POST', '/api/settings', { remote_access: on });
    } catch (err) { toast(err.message, true); }
    draw();
  });
  $('tab-settings').addEventListener('click', async (e) => {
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

applyStaticText();
bind();
showTab(location.hash.slice(1));
connect();
if (DEMO.on) setInterval(demoTick, 500);
