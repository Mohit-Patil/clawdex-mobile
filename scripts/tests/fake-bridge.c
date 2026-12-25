// Stands in for the bridge program. It has its name, answers /health and /status, prints the agents
// for `agents --json`, and writes down how it was started and what signals it got.
//
//   FAKE_BRIDGE_DIR    the folder for its files: agents.json, notes and status.json are what it
//                      answers, starts, env, cwd and signals are what it writes
//   FAKE_BRIDGE_START  the seconds that it needs until it answers
//   FAKE_BRIDGE_STOP   the seconds that it needs to end after a signal, or "never"

#include <arpa/inet.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

extern char **environ;
static int signals[2];

static const char *setting(const char *name, const char *otherwise) {
  const char *value = getenv(name);
  return value ? value : otherwise;
}

static FILE *open_file(const char *name, const char *mode) {
  char path[4096];
  snprintf(path, sizeof path, "%s/%s", setting("FAKE_BRIDGE_DIR", "."), name);
  return fopen(path, mode);
}

static void on_signal(int number) {
  char byte = (char)number;
  if (write(signals[1], &byte, 1) < 0) {
    _exit(3);
  }
}

static double now(void) {
  struct timespec time;
  clock_gettime(CLOCK_MONOTONIC, &time);
  return time.tv_sec + time.tv_nsec / 1e9;
}

// The text is empty when there is no such file.
static void read_file(const char *name, char *text, size_t size) {
  FILE *file = open_file(name, "r");
  text[file ? fread(text, 1, size - 1, file) : 0] = 0;
  if (file) {
    fclose(file);
  }
}

static void note_env(void) {
  char folder[4096];
  FILE *file = open_file("cwd", "w");
  fputs(getcwd(folder, sizeof folder), file);
  fclose(file);
  file = open_file("env", "w");
  for (char **entry = environ; *entry; entry++) {
    fprintf(file, "%s\n", *entry);
  }
  fclose(file);
}

static void note_start(void) {
  FILE *file = open_file("starts", "a");
  fprintf(file, "%d\n", getpid());
  fclose(file);
}

static int list_agents(void) {
  static char text[65536];
  note_env();
  read_file("notes", text, sizeof text);
  fputs(text, stderr);
  read_file("agents.json", text, sizeof text);
  fputs(text, stdout);
  return *text ? 0 : 1;
}

static int listen_on(const char *host, int port) {
  struct sockaddr_in address = {.sin_family = AF_INET, .sin_port = htons((unsigned short)port)};
  int server = socket(AF_INET, SOCK_STREAM, 0), on = 1;
  setsockopt(server, SOL_SOCKET, SO_REUSEADDR, &on, sizeof on);
  if (inet_pton(AF_INET, host, &address.sin_addr) != 1 ||
      bind(server, (struct sockaddr *)&address, sizeof address) != 0 || listen(server, 16) != 0) {
    fprintf(stderr, "cannot listen on %s:%d\n", host, port);
    exit(1);
  }
  return server;
}

static void answer(int client) {
  static char request[8192], body[65536], header[256], credentials[1024];
  ssize_t length = read(client, request, sizeof request - 1);
  int status = 200;
  request[length > 0 ? length : 0] = 0;
  snprintf(credentials, sizeof credentials, "Bearer %s\r\n", setting("BRIDGE_AUTH_TOKEN", ""));
  strcpy(body, "{}");
  if (strncmp(request, "GET /status ", 12) == 0) {
    if (!strstr(request, credentials)) {
      status = 401;
    } else {
      read_file("status.json", body, sizeof body);
    }
  }
  snprintf(header, sizeof header, "HTTP/1.1 %d X\r\nconnection: close\r\ncontent-length: %zu\r\n\r\n",
           status, strlen(body));
  if (write(client, header, strlen(header)) < 0 || write(client, body, strlen(body)) < 0) {
    fprintf(stderr, "a client went away\n");
  }
  close(client);
}

int main(int count, char **arguments) {
  const char *stop = setting("FAKE_BRIDGE_STOP", "0");
  double end = 0;
  char number;

  if (count == 3 && !strcmp(arguments[1], "agents") && !strcmp(arguments[2], "--json")) {
    return list_agents();
  }

  if (pipe(signals) != 0) {
    return 3;
  }
  signal(SIGINT, on_signal);
  signal(SIGTERM, on_signal);
  signal(SIGPIPE, SIG_IGN);
  note_env();
  usleep((useconds_t)(atof(setting("FAKE_BRIDGE_START", "0")) * 1e6));
  int server = listen_on(setting("BRIDGE_HOST", "127.0.0.1"), atoi(setting("BRIDGE_PORT", "8787")));
  note_start();

  while (!end || now() < end) {
    struct pollfd inputs[] = {{signals[0], POLLIN, 0}, {server, POLLIN, 0}};
    poll(inputs, end ? 1 : 2, end ? 20 : -1);
    if (inputs[0].revents && read(signals[0], &number, 1) == 1) {
      FILE *file = open_file("signals", "a");
      fprintf(file, "%s\n", number == SIGINT ? "INT" : "TERM");
      fclose(file);
      if (!end) {
        close(server);
        end = strcmp(stop, "never") == 0 ? 1e18 : now() + atof(stop);
      }
    } else if (!end && inputs[1].revents) {
      answer(accept(server, NULL, NULL));
    }
  }
  return 0;
}
