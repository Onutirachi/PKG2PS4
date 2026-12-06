#include "ps4.h"

#include "log.h"

void log_rotate(void) {
  struct stat st;
  if (stat(LOG_PATH, &st) == 0 && st.st_size > LOG_MAX_BYTES) {
    int fd = open(LOG_PATH, O_WRONLY | O_TRUNC, 0666);
    if (fd >= 0) close(fd);
  }
}

void log_write(const char *line, int len) {
  int fd = open(LOG_PATH, O_WRONLY | O_CREAT | O_APPEND, 0666);
  if (fd < 0) return;
  write(fd, line, len);
  close(fd);
}
