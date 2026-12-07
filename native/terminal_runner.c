#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/prctl.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

/* Private stdio protocol: type:u8, length:u32be, payload. 0=data, 1=resize,
 * 2=EOF. stdout is raw terminal data. Only the owning app writes these pipes. */
static volatile sig_atomic_t stopping = 0;
static void stop_requested(int value) { stopping = value; }
static int nonblocking(int fd) {
    int flags = fcntl(fd, F_GETFL);
    return flags < 0 ? -1 : fcntl(fd, F_SETFL, flags | O_NONBLOCK);
}
static int dimension(const char *text) {
    char *end = NULL;
    long value = strtol(text, &end, 10);
    return end && !*end && value >= 1 && value <= 1000 ? (int) value : -1;
}

int main(int argc, char **argv) {
    if (argc < 4) return 64;
    int columns = dimension(argv[1]), rows = dimension(argv[2]);
    if (columns < 0 || rows < 0) return 64;
    struct sigaction action = {0};
    action.sa_handler = stop_requested;
    sigemptyset(&action.sa_mask);
    sigaction(SIGTERM, &action, NULL);
    sigaction(SIGINT, &action, NULL);
    sigaction(SIGHUP, &action, NULL);
    signal(SIGPIPE, SIG_IGN);
    int master = posix_openpt(O_RDWR | O_NOCTTY | O_CLOEXEC);
    if (master < 0 || grantpt(master) < 0 || unlockpt(master) < 0) {
        perror("terminal-runner: open PTY"); return 70;
    }
    char slave_name[128];
    if (ptsname_r(master, slave_name, sizeof(slave_name)) != 0) return 70;
    struct winsize size = { .ws_row = (unsigned short) rows, .ws_col = (unsigned short) columns };
    if (ioctl(master, TIOCSWINSZ, &size) < 0) return 70;
    if (nonblocking(master) < 0 || nonblocking(STDOUT_FILENO) < 0) return 70;
    pid_t parent = getpid();
    pid_t child = fork();
    if (child < 0) return 71;
    if (child == 0) {
        signal(SIGTERM, SIG_DFL); signal(SIGINT, SIG_DFL); signal(SIGHUP, SIG_DFL); signal(SIGPIPE, SIG_DFL);
        if (prctl(PR_SET_PDEATHSIG, SIGKILL) < 0 || getppid() != parent || setsid() < 0) _exit(72);
        int slave = open(slave_name, O_RDWR);
        if (slave < 0 || ioctl(slave, TIOCSCTTY, 0) < 0) _exit(72);
        if (dup2(slave, STDIN_FILENO) < 0 || dup2(slave, STDOUT_FILENO) < 0 || dup2(slave, STDERR_FILENO) < 0) _exit(72);
        if (slave > STDERR_FILENO) close(slave);
        close(master);
        execvp(argv[3], &argv[3]);
        perror("terminal-runner: exec"); _exit(127);
    }
    /* At most one frame in each direction is pending. Backpressure in either
     * direction must still allow the other direction and stop signals to run. */
    unsigned char incoming[8197], input[8192], output[8192];
    size_t used = 0, expected = 5;
    size_t input_used = 0, input_sent = 0, output_used = 0, output_sent = 0;
    int input_closed = 0, pty_closed = 0, failed = 0;
    while (!stopping) {
        if (pty_closed && output_used == 0) break;
        short master_events = (output_used == 0 ? POLLIN : 0) | (input_used ? POLLOUT : 0);
        struct pollfd fds[3] = {
            { pty_closed || !master_events ? -1 : master, master_events, 0 },
            { input_closed || input_used || pty_closed ? -1 : STDIN_FILENO, POLLIN, 0 },
            { output_used ? STDOUT_FILENO : -1, POLLOUT, 0 }
        };
        int ready = poll(fds, 3, 500);
        if (ready < 0 && errno == EINTR) continue;
        if (ready < 0) { failed = 1; break; }
        if (stopping) break;
        if ((fds[0].revents | fds[1].revents | fds[2].revents) & POLLNVAL) { failed = 1; break; }
        if (fds[2].revents & (POLLOUT | POLLHUP | POLLERR)) {
            ssize_t count = write(STDOUT_FILENO, output + output_sent, output_used - output_sent);
            if (count > 0) {
                output_sent += (size_t) count;
                if (output_sent == output_used) output_sent = output_used = 0;
            } else if (count == 0 || (errno != EINTR && errno != EAGAIN && errno != EWOULDBLOCK)) {
                failed = 1; break;
            }
        }
        if (output_used == 0 && (fds[0].revents & (POLLIN | POLLHUP | POLLERR))) {
            ssize_t count = read(master, output, sizeof(output));
            if (count > 0) output_used = (size_t) count;
            else if (count == 0 || errno == EIO) pty_closed = 1;
            else if (errno != EINTR && errno != EAGAIN && errno != EWOULDBLOCK) { failed = 1; break; }
        }
        if (input_used && !pty_closed && (fds[0].revents & (POLLOUT | POLLHUP | POLLERR))) {
            ssize_t count = write(master, input + input_sent, input_used - input_sent);
            if (count > 0) {
                input_sent += (size_t) count;
                if (input_sent == input_used) input_sent = input_used = 0;
            } else if (count < 0 && errno == EIO) {
                /* A closed slave may still have buffered output to drain. */
                input_closed = 1; input_sent = input_used = 0;
            } else if (count == 0 || (errno != EINTR && errno != EAGAIN && errno != EWOULDBLOCK)) {
                failed = 1; break;
            }
        }
        if (fds[1].revents & (POLLIN | POLLHUP | POLLERR)) {
            ssize_t count = read(STDIN_FILENO, incoming + used, expected - used);
            if (count < 0 && errno == EINTR) continue;
            if (count <= 0) {
                if (used) { failed = 1; break; }
                input[0] = 4; input_used = 1;
                input_closed = 1;
                continue;
            }
            used += (size_t) count;
            if (used == 5 && expected == 5) {
                uint32_t length = ((uint32_t) incoming[1] << 24) | ((uint32_t) incoming[2] << 16)
                    | ((uint32_t) incoming[3] << 8) | incoming[4];
                if (length > 8192 || incoming[0] > 2 || (incoming[0] == 1 && length != 4)
                    || (incoming[0] == 2 && length != 0)) { failed = 1; break; }
                expected = 5 + length;
            }
            if (used == expected) {
                if (incoming[0] == 0) {
                    input_used = used - 5;
                    memcpy(input, incoming + 5, input_used);
                }
                if (incoming[0] == 1) {
                    unsigned int cols = ((unsigned int) incoming[5] << 8) | incoming[6];
                    unsigned int lines = ((unsigned int) incoming[7] << 8) | incoming[8];
                    if (!cols || cols > 1000 || !lines || lines > 1000) { failed = 1; break; }
                    size.ws_col = (unsigned short) cols; size.ws_row = (unsigned short) lines;
                    if (ioctl(master, TIOCSWINSZ, &size) < 0) { failed = 1; break; }
                }
                if (incoming[0] == 2) {
                    input[0] = 4; input_used = 1;
                    input_closed = 1;
                }
                used = 0; expected = 5;
            }
        }
        siginfo_t info = {0};
        if (waitid(P_PID, (id_t) child, &info, WEXITED | WNOHANG | WNOWAIT) == 0 &&
            info.si_pid == child && ready == 0 && output_used == 0) break;
    }
    /* Child PID stays unreaped until after signalling, so a recycled PID cannot be targeted. */
    close(master);
    kill(-child, SIGKILL);
    kill(child, SIGKILL);
    int status = 0;
    while (waitpid(child, &status, 0) < 0 && errno == EINTR) { }
    if (stopping) return 128 + stopping;
    if (failed) return 74;
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
