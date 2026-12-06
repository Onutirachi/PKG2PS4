#include "ps4.h"

#include "install.h"
#include "log.h"

// Parâmetros de registro de download (layout do sistema: não mudar).
typedef struct {
  int user_id;
  int entitlement_type;
  const char *id;
  const char *content_url;
  const char *content_ex_url;
  const char *content_name;
  const char *icon_path;
  const char *sku_id;
  int option;
  const char *playgo_scenario_id;
  const char *release_date;
  const char *package_type;
  const char *package_sub_type;
  uint64_t package_size;
} bgft_download_param_t;

#define BGFT_OPTION_DISABLE_CDN_QUERY_PARAM 0x10000
#define BGFT_ERROR_ALREADY_INITIALIZED ((int)0x80990001)

typedef int (*fn_void_t)(void);
typedef int (*fn_init_t)(void *);
typedef int (*fn_register_t)(const bgft_download_param_t *, int *);
typedef int (*fn_task_t)(int);
typedef int (*fn_progress_t)(int, install_progress_t *);
typedef int (*fn_exists_t)(const char *, int *);
typedef int (*fn_getsize_t)(const char *, uint64_t *);
typedef int (*fn_user_init_t)(void *);
typedef int (*fn_user_get_t)(int *);

static struct {
  int ready;
  int error;
  fn_register_t register_task;
  fn_register_t register_patch;
  fn_task_t start_task;
  fn_task_t start_playgo;
  fn_task_t pause_task;
  fn_task_t resume_task;
  fn_task_t stop_task;
  fn_task_t unregister_task;
  fn_progress_t get_progress;
  fn_exists_t app_exists;
  fn_getsize_t app_get_size;
  fn_user_get_t foreground_user;
} g;

static ScePthreadMutex g_lock;

void install_setup(void) {
  scePthreadMutexInit(&g_lock, NULL, "pkg2ps4_install");
}

static void lock(void) {
  scePthreadMutexLock(&g_lock);
}

static void unlock(void) {
  scePthreadMutexUnlock(&g_lock);
}

static void *sym(int module, const char *name) {
  void *fn = NULL;
  syscall(591, module, name, &fn);
  return fn;
}

// Primeira função encontrada dentre os dois nomes (as variantes mudam entre firmwares).
// Atenção: nada de tabelas estáticas de ponteiros no payload; ele roda em endereço desconhecido e
// ninguém corrige ponteiros gravados em dados (ver build.sh).
static void *sym2(int module, const char *a, const char *b) {
  void *fn = sym(module, a);
  if (!fn && b) fn = sym(module, b);
  return fn;
}

static int load_module(const char *path) {
  int handle = -1;
  int rc = syscall(594, path, 0, &handle, 0);
  LOG("install: load %s rc=0x%x handle=%d", path, rc, handle);
  return (rc == 0 && handle > 0) ? handle : -1;
}

static int do_init(void) {
  if (g.ready) return 0;
  if (g.error) return g.error;

  int inst = load_module("/system/common/lib/libSceAppInstUtil.sprx");
  int bgft = load_module("/system/common/lib/libSceBgft.sprx");
  int user = load_module("libSceUserService.sprx");
  if (inst < 0 || bgft < 0) {
    g.error = INSTALL_ERR_INIT;
    return g.error;
  }

  fn_void_t inst_init = (fn_void_t)sym(inst, "sceAppInstUtilInitialize");
  fn_init_t bgft_init = (fn_init_t)sym(bgft, "sceBgftServiceIntInit");
  g.app_exists = (fn_exists_t)sym(inst, "sceAppInstUtilAppExists");
  g.app_get_size = (fn_getsize_t)sym(inst, "sceAppInstUtilAppGetSize");

  g.register_task = (fn_register_t)sym2(bgft, "sceBgftServiceIntDownloadRegisterTask", NULL);
  g.register_patch = (fn_register_t)sym2(bgft, "sceBgftServiceIntDebugDownloadRegisterPkg", NULL);
  g.start_task = (fn_task_t)sym2(bgft, "sceBgftServiceDownloadStartTask", "sceBgftServiceIntDownloadStartTask");
  g.start_playgo = (fn_task_t)sym2(bgft, "sceBgftServiceDownloadStartPlayGoTask", "sceBgftServiceIntDownloadStartPlayGoTask");
  g.pause_task = (fn_task_t)sym2(bgft, "sceBgftServiceDownloadPauseTask", "sceBgftServiceIntDownloadPauseTask");
  g.resume_task = (fn_task_t)sym2(bgft, "sceBgftServiceDownloadResumeTask", "sceBgftServiceIntDownloadResumeTask");
  g.stop_task = (fn_task_t)sym2(bgft, "sceBgftServiceDownloadStopTask", "sceBgftServiceIntDownloadStopTask");
  g.unregister_task = (fn_task_t)sym2(bgft, "sceBgftServiceDownloadUnregisterTask", "sceBgftServiceIntDownloadUnregisterTask");
  g.get_progress = (fn_progress_t)sym2(bgft, "sceBgftServiceDownloadGetProgress", "sceBgftServiceIntDownloadGetProgress");

  if (user > 0) {
    fn_user_init_t user_init = (fn_user_init_t)sym(user, "sceUserServiceInitialize");
    g.foreground_user = (fn_user_get_t)sym(user, "sceUserServiceGetForegroundUser");
    if (user_init) {
      struct { uint32_t priority; } params = {0x2BC};
      int rc = user_init(&params);
      LOG("install: sceUserServiceInitialize=0x%x", rc);
    }
  }

  LOG("install: funções reg=%d patch=%d start=%d playgo=%d prog=%d pause=%d stop=%d unreg=%d exists=%d user=%d",
      !!g.register_task, !!g.register_patch, !!g.start_task, !!g.start_playgo, !!g.get_progress,
      !!g.pause_task, !!g.stop_task, !!g.unregister_task, !!g.app_exists, !!g.foreground_user);

  if (inst_init) {
    int rc = inst_init();
    LOG("install: sceAppInstUtilInitialize=0x%x", rc);
  }
  if (!bgft_init || !g.register_task || !g.get_progress || (!g.start_task && !g.start_playgo)) {
    g.error = INSTALL_ERR_NO_FUNC;
    return g.error;
  }

  // Memória de trabalho do BGFT (1 MiB), mapeada uma vez e nunca liberada.
  struct {
    void *mem;
    uint64_t size;
  } params;
  params.size = 0x100000;
  params.mem = (void *)syscall(477, NULL, params.size, 3 /* RW */, 0x1002 /* PRIVATE|ANON */, -1, 0);
  int rc = bgft_init(&params);
  LOG("install: sceBgftServiceIntInit=0x%x", rc);
  if (rc != 0 && rc != BGFT_ERROR_ALREADY_INITIALIZED) {
    g.error = rc;
    return rc;
  }
  g.ready = 1;
  return 0;
}

int install_init(void) {
  lock();
  int rc = do_init();
  unlock();
  return rc;
}

int install_start(const install_request_t *req, int *task_id) {
  lock();
  int rc = do_init();
  if (rc != 0) goto out;

  int user_id = 0x10000000;  // usuário padrão se não houver um em primeiro plano
  if (g.foreground_user) {
    int uid = -1;
    if (g.foreground_user(&uid) == 0 && uid > 0) user_id = uid;
  }

  bgft_download_param_t p;
  memset(&p, 0, sizeof(p));
  p.user_id = user_id;
  p.entitlement_type = 5;
  p.id = req->content_id;
  p.content_url = req->url;
  p.content_name = req->title;
  p.icon_path = req->icon_path ? req->icon_path : "";
  p.option = BGFT_OPTION_DISABLE_CDN_QUERY_PARAM;
  p.playgo_scenario_id = "0";
  p.package_type = req->package_type;
  p.package_sub_type = "";
  p.package_size = req->size;

  int tid = -1;
  if (req->is_patch && g.register_patch) {
    rc = g.register_patch(&p, &tid);
  } else {
    rc = g.register_task(&p, &tid);
  }
  LOG("install: registro %s tipo=%s patch=%d user=0x%x -> rc=0x%x task=%d", req->content_id,
      req->package_type, req->is_patch, user_id, rc, tid);
  if (rc != 0) goto out;

  int start_rc = g.start_playgo ? g.start_playgo(tid) : g.start_task(tid);
  LOG("install: início task=%d rc=0x%x", tid, start_rc);
  if (start_rc != 0 && g.start_playgo && g.start_task) {
    start_rc = g.start_task(tid);
    LOG("install: início (alternativo) task=%d rc=0x%x", tid, start_rc);
  }
  *task_id = tid;
  rc = 0;  // tarefa registrada; falha no início aparece no progresso (error_result)
out:
  unlock();
  return rc;
}

int install_progress(int task_id, install_progress_t *out) {
  lock();
  int rc = do_init();
  if (rc == 0) {
    memset(out, 0, sizeof(*out));
    rc = g.get_progress(task_id, out);
  }
  unlock();
  return rc;
}

int install_task_op(int task_id, task_op_t op) {
  lock();
  int rc = do_init();
  if (rc == 0) {
    fn_task_t fn = NULL;
    switch (op) {
      case TASK_PAUSE: fn = g.pause_task; break;
      case TASK_RESUME: fn = g.resume_task; break;
      case TASK_STOP: fn = g.stop_task; break;
      case TASK_UNREGISTER: fn = g.unregister_task; break;
    }
    rc = fn ? fn(task_id) : INSTALL_ERR_NO_FUNC;
    LOG("install: op %d task=%d rc=0x%x", (int)op, task_id, rc);
  }
  unlock();
  return rc;
}

int install_app_exists(const char *title_id, int *exists, uint64_t *size) {
  lock();
  int rc = do_init();
  if (rc == 0) {
    *exists = 0;
    *size = 0;
    rc = g.app_exists ? g.app_exists(title_id, exists) : INSTALL_ERR_NO_FUNC;
    if (rc == 0 && *exists && g.app_get_size) {
      if (g.app_get_size(title_id, size) != 0) *size = 0;
    }
  }
  unlock();
  return rc;
}
