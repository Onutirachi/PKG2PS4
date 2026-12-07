'use strict';

// Idioma da página (T056): pt-BR e inglês. Segue o navegador (pt-* → pt-BR, qualquer outro → inglês),
// a não ser que a pessoa escolha nas Configurações (guardado neste navegador; trocar recarrega a
// página). Os textos que vêm do servidor (erros do console, do disco…) continuam em português.

const LANG_KEY = 'pkg2ps4.lang';
const LANGS = ['pt-BR', 'en'];

function browserLang() {
  const list = navigator.languages?.length ? navigator.languages : [navigator.language || ''];
  return list.some((l) => /^pt\b/i.test(l)) ? 'pt-BR' : 'en';
}

function storedLang() {
  try {
    const v = localStorage.getItem(LANG_KEY);
    return LANGS.includes(v) ? v : null;
  } catch {
    return null;
  }
}

const LANG = storedLang() || browserLang();
const LOCALE = LANG;

// Valor com { one, other }: escolhido por `n`. `{nome}` é trocado pelo parâmetro (número formatado
// no idioma da página).
const STRINGS = {
  'pt-BR': {
    // menu e faixas
    'nav.sections': 'Seções',
    'nav.library': 'Biblioteca',
    'nav.ps4': 'No PS4',
    'nav.settings': 'Configurações',
    'conn.title': 'Ligação com o servidor',
    'conn.connecting': 'Conectando…',
    'conn.reconnecting': 'Reconectando…',
    'conn.ok': 'Conectado',
    'conn.down': 'Sem ligação; reconectando…',
    'bar.offline': 'Sem ligação com o servidor. Reconectando…',
    'bar.noip': 'Informe o IP do PS4 em <a href="#settings">Configurações</a>.',
    'bar.demo': 'Modo demonstração: nada vai para o PS4; os envios são simulados nesta página. <a href="/">Sair</a>',
    'side.ip': 'PS4 {ip}',
    'side.noip': 'PS4 sem IP',
    'storage.title': 'Armazenamento',
    'storage.sum': '{free} livres',
    'now.title': 'Ver o que está instalando',
    'now.waiting': { one: '{n} esperando a vez', other: '{n} esperando a vez' },
    'now.failed': { one: '{n} falha', other: '{n} falhas' },

    // tempo
    'ago.now': 'há pouco',
    'ago.min': 'há {n} min',
    'ago.h': 'há {n} h',
    'ago.date': 'em {date}',
    'rest': 'falta {t}',

    // tipos e estados
    'role.base': 'Base',
    'role.patch': 'Atualização',
    'role.dlc': 'DLC',
    'role.other': 'Outro',
    'state.queued': 'Esperando a vez',
    'state.preparing': 'Preparando o console',
    'state.sending': 'Enviando ao console',
    'state.transferring': 'Transferindo',
    'state.installing': 'Instalando',
    'state.done': 'Concluído',
    'state.failed': 'Falhou',
    'state.paused': 'Pausado',
    'state.cancelled': 'Cancelado',
    'request.pause': 'Pausando…',
    'request.resume': 'Retomando…',
    'request.cancel': 'Cancelando…',
    'request.other': 'Aguardando…',
    'xfer.installing': 'Instalando no PS4',
    'act.cancel': 'Cancelar',
    'act.pause': 'Pausar',
    'act.resume': 'Retomar',
    'act.retry': 'Tentar de novo',
    'act.install': 'Instalar',
    'act.installTitle': 'Instalar no PS4',
    'act.installAll': 'Instalar tudo',
    'act.installN': { one: 'Instalar 1', other: 'Instalar os {n}' },

    // situação de um arquivo
    'block.installed': 'Já está no PS4 nesta versão.',
    'block.older': 'O PS4 tem uma versão mais nova.',
    'block.olderV': 'O PS4 tem uma versão mais nova (v{v}).',
    'block.baseMissing': 'Instale o jogo base antes.',
    'badge.none': 'Não instalado',
    'badge.onPs4': 'No PS4: v{v}',
    'badge.installed': 'Instalado',
    'badge.baseMissing': 'Depois da base',
    'badge.baseMissingTitle': 'O jogo base ainda não está no PS4. O Instalar tudo do jogo manda os dois, a base primeiro.',
    'row.otherEdition': 'De outra edição: feita para {tid}; o jogo {host} aceita',
    'row.parts': { one: '{n} parte', other: '{n} partes' },
    'row.fw': 'Firmware mínimo do PS4',
    'tag.license': 'só licença',
    'tag.licenseTitle': 'DLC só licença: não traz dados, libera conteúdo que já vem no jogo. No PS4 ela aparece sem nome e com ícone de interrogação (só com o jogo instalado): é normal, o console guarda só a licença.',
    'row.noBase': 'Sem o jogo base no PS4 nem indo para ele',

    // Biblioteca
    'lib.add': 'Adicionar arquivos',
    'lib.refresh': 'Atualizar',
    'lib.refreshTitle': 'Ler as pastas de novo',
    'lib.search': 'Buscar nome, Title ID ou arquivo',
    'lib.searchLabel': 'Buscar na biblioteca',
    'lib.filter': 'Filtro',
    'filter.all': 'Todos',
    'filter.new': 'Não instalados',
    'filter.update': 'Atualizações',
    'filter.installed': 'Instalados',
    'filter.active': 'Instalando',
    'lib.clear': 'Limpar falhas',
    'lib.clearTitle': 'Tirar da lista os envios que falharam ou foram cancelados',
    'lib.reading': 'Lendo os PKGs… {done} de {total}',
    'lib.looking': 'Procurando PKGs…',
    'lib.count': { one: '{n} PKG', other: '{n} PKGs' },
    'lib.updated': 'atualizada {ago}',
    'lib.ps4NotRead': 'PS4 ainda não lido',
    'lib.noFolders': 'Nenhuma pasta cadastrada',
    'lib.noFoldersPick': 'Escolha a pasta com seus PKGs (as subpastas entram junto) ou arquivos soltos.',
    'lib.noFoldersSettings': 'Cadastre as pastas com seus PKGs em <a href="#settings">Configurações</a>.',
    'lib.pickFolder': 'Escolher pasta',
    'lib.nameless': 'jogo base fora da biblioteca e do PS4',
    'lib.onPs4': '{v} no PS4',
    'lib.installedOnPs4': 'instalado no PS4',
    'lib.packages': { one: '{n} pacote', other: '{n} pacotes' },
    'lib.nothingActive': 'Nada instalando',
    'lib.nothingActiveHint': 'Use Instalar num jogo para mandar ao PS4.',
    'lib.nothingFound': 'Nada encontrado',
    'lib.nothingFoundHint': 'Nenhum PKG combina com a busca ou o filtro.',
    'lib.readingFolders': 'Lendo as pastas…',
    'lib.noPkgs': 'Nenhum PKG encontrado',
    'lib.noPkgsHint': 'As pastas cadastradas não têm arquivos .pkg.',
    'lib.others': 'Outros arquivos',
    'lib.othersWhy': 'sem o jogo base ou ilegíveis',
    'lib.othersTitle': 'O jogo {tid} não está na biblioteca nem no PS4',
    'lib.baseNotFound': 'Base não encontrada',
    'lib.unreadable': 'Ilegível',

    // envios
    'toast.sentOne': 'Mandado para o PS4.',
    'toast.sentMany': { one: '{n} item mandado para o PS4.', other: '{n} itens mandados para o PS4; instalam um por vez.' },
    'toast.alreadyOne': 'Esse já está indo para o PS4.',
    'toast.alreadyMany': 'Esses já estão indo para o PS4.',
    'confirm.installAll': 'Mandar {what} para o PS4?',
    'confirm.cancel': 'Cancelar a instalação de "{title}"?\nA tarefa sai do console e o que já foi transferido se perde.',

    // No PS4
    'ps4.refreshTitle': 'Ler o console de novo',
    'ps4.search': 'Buscar nome ou Title ID',
    'ps4.searchLabel': 'Buscar no PS4',
    'ps4.reading': 'Lendo o console…',
    'ps4.err': 'Não foi possível ler o console.',
    'ps4.errStale': 'Não foi possível ler o console. A lista é da última leitura, feita {ago}.',
    'ps4.waiting': 'Leitura esperando os envios terminarem',
    'ps4.count': { one: '{n} item', other: '{n} itens' },
    'ps4.read': 'lido {ago}',
    'ps4.notRead': 'O console ainda não foi lido',
    'ps4.notReadHint': 'A lista vem do FTP do GoldHEN (porta 2121). Deixe o PS4 ligado, com o GoldHEN carregado.',
    'ps4.empty': 'Nada instalado',
    'ps4.emptyHint': 'Nenhum jogo, atualização ou DLC no console.',
    'ps4.nothingFoundHint': 'Nenhum item combina com a busca.',
    'ps4.external': 'Armazen. Externo',
    'ps4.internal': 'Armazen. Interno',
    'ps4.free': '{free} livres de {total}',
    'ps4.used': '{pct} ocupado',

    // Configurações
    'cfg.ipHint': 'Procure o console na rede ou digite o IP dele (no PS4: Configurações › Rede › Ver status da conexão).',
    'find.button': 'Procurar PS4',
    'find.finding': 'Procurando…',
    'find.wait': 'Procurando consoles na rede…',
    'find.none': 'Nenhum PS4 respondeu. Confira se o console está ligado e na mesma rede do PC, ou digite o IP. Com firewall no PC (comum no Linux), libere a porta UDP 12987.',
    'find.on': 'Ligado',
    'find.standby': 'Em repouso',
    'find.use': 'Usar este',
    'find.inUse': 'Em uso',
    'bar.foundOne': 'PS4 encontrado na rede: {name} ({ip}).',
    'bar.foundMany': '{n} consoles PS4 encontrados na rede. Escolha um em <a href="#settings">Configurações</a>.',
    'toast.consoleChosen': 'Usando {name} ({ip}).',
    'cfg.ipPlaceholder': 'ex.: 192.168.0.200',
    'cfg.ipLabel': 'IP do PS4',
    'cfg.save': 'Salvar',
    'cfg.test': 'Testar conexão',
    'cfg.testing': 'Testando…',
    'cfg.testWait': 'Conversando com o console; leva alguns segundos…',
    'cfg.testedOn': 'Testado em {ip} (o salvo é {saved}).',
    'cfg.testedUnsaved': 'Testado em {ip} (ainda não salvo).',
    'cfg.remote': 'Acesso pela rede',
    'cfg.remoteHint': 'Abrir esta página no celular ou em outro aparelho da rede. Sem senha: quem estiver na mesma rede pode instalar e cancelar envios.',
    'cfg.remoteSwitch': 'Permitir acesso pela rede',
    'cfg.lanOpen': 'No outro aparelho, abra',
    'cfg.lanNone': 'Não achei o endereço deste PC na rede.',
    'cfg.folders': 'Pastas da biblioteca',
    'cfg.foldersHint': 'Os PKGs destas pastas (e das subpastas) aparecem na Biblioteca.',
    'cfg.folderPlaceholder': 'Caminho da pasta, ex.: E:\\Jogos\\PS4',
    'cfg.folderLabel': 'Caminho da pasta',
    'cfg.addFolder': 'Adicionar pasta',
    'cfg.rmFolder': 'Remover pasta',
    'cfg.rmTitle': 'Tirar da biblioteca',
    'cfg.noFolders': 'Nenhuma pasta cadastrada.',
    'cfg.files': 'Arquivos avulsos',
    'cfg.filesHint': 'PKGs fora das pastas cadastradas.',
    'cfg.filePlaceholder': 'Caminho do arquivo .pkg',
    'cfg.fileLabel': 'Caminho do arquivo',
    'cfg.pickFiles': 'Escolher arquivos',
    'cfg.addFile': 'Adicionar arquivo',
    'cfg.rmFile': 'Remover arquivo',
    'cfg.noFiles': 'Nenhum arquivo avulso.',
    'cfg.lang': 'Idioma · Language',
    'cfg.langHint': 'Fica guardado neste navegador.',
    'cfg.langAuto': 'Automático (o do navegador)',

    // avisos
    'toast.pickFolder': 'Escolha a pasta na janela que abriu no PC.',
    'toast.pickFiles': 'Escolha os arquivos na janela que abriu no PC.',
    'toast.folderAdded': 'Pasta adicionada; lendo os PKGs.',
    'toast.folderKnown': 'Essa pasta já está na biblioteca.',
    'toast.filesAdded': { one: '{n} arquivo adicionado; lendo os PKGs.', other: '{n} arquivos adicionados; lendo os PKGs.' },
    'toast.filesKnown': { one: 'Um arquivo já estava na biblioteca.', other: '{n} arquivos já estavam na biblioteca.' },
    'toast.fileAdded': 'Arquivo adicionado.',
    'toast.fileKnown': 'Esse arquivo já está na biblioteca.',
    'toast.ipSaved': 'IP do PS4 salvo.',
    'error.http': 'erro {status}',
    'demo.only': 'Na demonstração só os envios simulados respondem.',
    'demo.refused': 'Demonstração: o console recusou o pacote (0x80990004).',
  },

  en: {
    'nav.sections': 'Sections',
    'nav.library': 'Library',
    'nav.ps4': 'On PS4',
    'nav.settings': 'Settings',
    'conn.title': 'Connection to the server',
    'conn.connecting': 'Connecting…',
    'conn.reconnecting': 'Reconnecting…',
    'conn.ok': 'Connected',
    'conn.down': 'No connection; reconnecting…',
    'bar.offline': 'No connection to the server. Reconnecting…',
    'bar.noip': 'Enter the PS4’s IP address in <a href="#settings">Settings</a>.',
    'bar.demo': 'Demo mode: nothing goes to the PS4; installs are simulated on this page. <a href="/">Exit</a>',
    'side.ip': 'PS4 {ip}',
    'side.noip': 'No PS4 IP',
    'storage.title': 'Storage',
    'storage.sum': '{free} free',
    'now.title': 'See what is installing',
    'now.waiting': { one: '{n} waiting', other: '{n} waiting' },
    'now.failed': { one: '{n} failed', other: '{n} failed' },

    'ago.now': 'just now',
    'ago.min': '{n} min ago',
    'ago.h': '{n} h ago',
    'ago.date': 'on {date}',
    'rest': '{t} left',

    'role.base': 'Base',
    'role.patch': 'Update',
    'role.dlc': 'DLC',
    'role.other': 'Other',
    'state.queued': 'Waiting its turn',
    'state.preparing': 'Preparing the console',
    'state.sending': 'Sending to the console',
    'state.transferring': 'Transferring',
    'state.installing': 'Installing',
    'state.done': 'Done',
    'state.failed': 'Failed',
    'state.paused': 'Paused',
    'state.cancelled': 'Cancelled',
    'request.pause': 'Pausing…',
    'request.resume': 'Resuming…',
    'request.cancel': 'Cancelling…',
    'request.other': 'Waiting…',
    'xfer.installing': 'Installing on the PS4',
    'act.cancel': 'Cancel',
    'act.pause': 'Pause',
    'act.resume': 'Resume',
    'act.retry': 'Try again',
    'act.install': 'Install',
    'act.installTitle': 'Install on the PS4',
    'act.installAll': 'Install all',
    'act.installN': { one: 'Install 1', other: 'Install all {n}' },

    'block.installed': 'Already on the PS4 in this version.',
    'block.older': 'The PS4 has a newer version.',
    'block.olderV': 'The PS4 has a newer version (v{v}).',
    'block.baseMissing': 'Install the base game first.',
    'badge.none': 'Not installed',
    'badge.onPs4': 'On PS4: v{v}',
    'badge.installed': 'Installed',
    'badge.baseMissing': 'After the base',
    'badge.baseMissingTitle': 'The base game is not on the PS4 yet. The game’s Install all sends both, base first.',
    'row.otherEdition': 'From another edition: made for {tid}; the game {host} accepts it',
    'row.parts': { one: '{n} part', other: '{n} parts' },
    'row.fw': 'Minimum PS4 firmware',
    'tag.license': 'license only',
    'tag.licenseTitle': 'License-only DLC: it carries no data and unlocks content already in the game. On the PS4 it shows up without a name and with a question-mark icon (only with the game installed): that’s normal, the console keeps only the license.',
    'row.noBase': 'No base game on the PS4 or on its way',

    'lib.add': 'Add files',
    'lib.refresh': 'Refresh',
    'lib.refreshTitle': 'Read the folders again',
    'lib.search': 'Search name, Title ID or file',
    'lib.searchLabel': 'Search the library',
    'lib.filter': 'Filter',
    'filter.all': 'All',
    'filter.new': 'Not installed',
    'filter.update': 'Updates',
    'filter.installed': 'Installed',
    'filter.active': 'Installing',
    'lib.clear': 'Clear failures',
    'lib.clearTitle': 'Remove failed or cancelled installs from the list',
    'lib.reading': 'Reading PKGs… {done} of {total}',
    'lib.looking': 'Looking for PKGs…',
    'lib.count': { one: '{n} PKG', other: '{n} PKGs' },
    'lib.updated': 'updated {ago}',
    'lib.ps4NotRead': 'PS4 not read yet',
    'lib.noFolders': 'No folders added',
    'lib.noFoldersPick': 'Choose the folder with your PKGs (subfolders included) or individual files.',
    'lib.noFoldersSettings': 'Add the folders with your PKGs in <a href="#settings">Settings</a>.',
    'lib.pickFolder': 'Choose folder',
    'lib.nameless': 'base game not in the library or on the PS4',
    'lib.onPs4': '{v} on PS4',
    'lib.installedOnPs4': 'installed on PS4',
    'lib.packages': { one: '{n} package', other: '{n} packages' },
    'lib.nothingActive': 'Nothing installing',
    'lib.nothingActiveHint': 'Use Install on a game to send it to the PS4.',
    'lib.nothingFound': 'Nothing found',
    'lib.nothingFoundHint': 'No PKG matches the search or filter.',
    'lib.readingFolders': 'Reading the folders…',
    'lib.noPkgs': 'No PKGs found',
    'lib.noPkgsHint': 'The library folders have no .pkg files.',
    'lib.others': 'Other files',
    'lib.othersWhy': 'no base game, or unreadable',
    'lib.othersTitle': 'Game {tid} is not in the library or on the PS4',
    'lib.baseNotFound': 'Base not found',
    'lib.unreadable': 'Unreadable',

    'toast.sentOne': 'Sent to the PS4.',
    'toast.sentMany': { one: '{n} item sent to the PS4.', other: '{n} items sent to the PS4; they install one at a time.' },
    'toast.alreadyOne': 'That one is already on its way to the PS4.',
    'toast.alreadyMany': 'Those are already on their way to the PS4.',
    'confirm.installAll': 'Send {what} to the PS4?',
    'confirm.cancel': 'Cancel installing "{title}"?\nThe task leaves the console and what was already transferred is lost.',

    'ps4.refreshTitle': 'Read the console again',
    'ps4.search': 'Search name or Title ID',
    'ps4.searchLabel': 'Search the PS4',
    'ps4.reading': 'Reading the console…',
    'ps4.err': 'Could not read the console.',
    'ps4.errStale': 'Could not read the console. The list is from the last reading, {ago}.',
    'ps4.waiting': 'Reading waits for installs to finish',
    'ps4.count': { one: '{n} item', other: '{n} items' },
    'ps4.read': 'read {ago}',
    'ps4.notRead': 'The console has not been read yet',
    'ps4.notReadHint': 'The list comes from GoldHEN’s FTP (port 2121). Keep the PS4 on, with GoldHEN loaded.',
    'ps4.empty': 'Nothing installed',
    'ps4.emptyHint': 'No games, updates or DLC on the console.',
    'ps4.nothingFoundHint': 'No item matches the search.',
    'ps4.external': 'External storage',
    'ps4.internal': 'Internal storage',
    'ps4.free': '{free} free of {total}',
    'ps4.used': '{pct} used',

    'cfg.ipHint': 'Search for the console on the network or enter its IP address (on the PS4: Settings › Network › View Connection Status).',
    'find.button': 'Find PS4',
    'find.finding': 'Searching…',
    'find.wait': 'Searching the network for consoles…',
    'find.none': 'No PS4 answered. Check that the console is on and on the same network as this PC, or enter its IP address. If this PC has a firewall (common on Linux), allow UDP port 12987.',
    'find.on': 'On',
    'find.standby': 'Rest mode',
    'find.use': 'Use this one',
    'find.inUse': 'In use',
    'bar.foundOne': 'PS4 found on the network: {name} ({ip}).',
    'bar.foundMany': '{n} PS4 consoles found on the network. Choose one in <a href="#settings">Settings</a>.',
    'toast.consoleChosen': 'Using {name} ({ip}).',
    'cfg.ipPlaceholder': 'e.g. 192.168.0.200',
    'cfg.ipLabel': 'PS4 IP address',
    'cfg.save': 'Save',
    'cfg.test': 'Test connection',
    'cfg.testing': 'Testing…',
    'cfg.testWait': 'Talking to the console; this takes a few seconds…',
    'cfg.testedOn': 'Tested on {ip} (the saved one is {saved}).',
    'cfg.testedUnsaved': 'Tested on {ip} (not saved yet).',
    'cfg.remote': 'Network access',
    'cfg.remoteHint': 'Open this page on your phone or another device on the network. No password: anyone on the same network can start and cancel installs.',
    'cfg.remoteSwitch': 'Allow network access',
    'cfg.lanOpen': 'On the other device, open',
    'cfg.lanNone': 'Couldn’t find this PC’s address on the network.',
    'cfg.folders': 'Library folders',
    'cfg.foldersHint': 'PKGs in these folders (and their subfolders) show up in the Library.',
    'cfg.folderPlaceholder': 'Folder path, e.g. E:\\Games\\PS4',
    'cfg.folderLabel': 'Folder path',
    'cfg.addFolder': 'Add folder',
    'cfg.rmFolder': 'Remove folder',
    'cfg.rmTitle': 'Remove from the library',
    'cfg.noFolders': 'No folders added.',
    'cfg.files': 'Individual files',
    'cfg.filesHint': 'PKGs outside the library folders.',
    'cfg.filePlaceholder': 'Path to the .pkg file',
    'cfg.fileLabel': 'File path',
    'cfg.pickFiles': 'Choose files',
    'cfg.addFile': 'Add file',
    'cfg.rmFile': 'Remove file',
    'cfg.noFiles': 'No individual files.',
    'cfg.lang': 'Language · Idioma',
    'cfg.langHint': 'Saved in this browser.',
    'cfg.langAuto': 'Automatic (the browser’s)',

    'toast.pickFolder': 'Choose the folder in the window that opened on the PC.',
    'toast.pickFiles': 'Choose the files in the window that opened on the PC.',
    'toast.folderAdded': 'Folder added; reading PKGs.',
    'toast.folderKnown': 'That folder is already in the library.',
    'toast.filesAdded': { one: '{n} file added; reading PKGs.', other: '{n} files added; reading PKGs.' },
    'toast.filesKnown': { one: 'One file was already in the library.', other: '{n} files were already in the library.' },
    'toast.fileAdded': 'File added.',
    'toast.fileKnown': 'That file is already in the library.',
    'toast.ipSaved': 'PS4 IP saved.',
    'error.http': 'error {status}',
    'demo.only': 'In demo mode only the simulated installs respond.',
    'demo.refused': 'Demo: the console refused the package (0x80990004).',
  },
};

function t(key, params = {}) {
  let s = STRINGS[LANG][key] ?? STRINGS['pt-BR'][key] ?? key;
  if (typeof s === 'object') s = params.n === 1 ? s.one : s.other;
  return s.replace(/\{(\w+)\}/g, (m, k) => {
    const v = params[k];
    if (v == null) return m;
    return typeof v === 'number' ? v.toLocaleString(LOCALE) : String(v);
  });
}

// Mensagem do servidor: { pt, en } (ou texto simples, de versão antiga) na língua da página.
function tx(v) {
  if (v == null) return '';
  if (typeof v === 'string') return v;
  return (LANG === 'en' ? v.en : v.pt) || v.pt || v.en || '';
}

// Textos fixos do HTML: data-i18n (texto), data-i18n-html (com link) e
// data-i18n-attr="atributo:chave;…".
function applyStaticText(root = document) {
  document.documentElement.lang = LANG;
  for (const el of root.querySelectorAll('[data-i18n]')) el.textContent = t(el.dataset.i18n);
  for (const el of root.querySelectorAll('[data-i18n-html]')) el.innerHTML = t(el.dataset.i18nHtml);
  for (const el of root.querySelectorAll('[data-i18n-attr]')) {
    for (const pair of el.dataset.i18nAttr.split(';')) {
      const [attr, key] = pair.split(':');
      if (attr && key) el.setAttribute(attr.trim(), t(key.trim()));
    }
  }
}

// Escolha nas Configurações: 'auto' volta a seguir o navegador.
function setLang(choice) {
  try {
    if (LANGS.includes(choice)) localStorage.setItem(LANG_KEY, choice);
    else localStorage.removeItem(LANG_KEY);
  } catch { /* sem localStorage: vale só o navegador */ }
  location.reload();
}

const langChoice = () => storedLang() || 'auto';
