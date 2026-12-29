/* The X side of the window rig (#1104, DEV-127): sends keys, clicks and scrolls to the window of a program with XTest on
 * a private display, and logs when that window was damaged (XDamage), all on one clock (CLOCK_MONOTONIC), so a key can be
 * followed to the next painted frame without anything inside the program. It works for any program, so the same
 * measure applies to old versions.
 *
 *   xrig -d :99 (-p PID | -F PIDFILE) -s script -o out.log [-t TAIL_SECS] [-w WAIT_SECS] [-f] [-R x,y,w,h] [-I]
 *
 * -p   find the top-level window whose _NET_WM_PID is PID (waits up to -w seconds, default 60)
 * -s   a script, one action per line, `<ms since start> <action> ...`:
 *        K <keysym hex> [mods [phase]]  a key press and release (mods: 1 shift, 2 ctrl, 4 alt); the keysym is looked up in the
 *                                keymap of the display (set it first: setxkbmap de)
 *        C <x> <y>               move the pointer to the point (window coordinates) and click button 1
 *        M <x> <y>               move the pointer
 *        G <x1> <y1> <x2> <y2>   drag with button 1 from the first point to the second
 *        W <up|down> <n>         n wheel steps at the pointer
 *        L <label>               only a mark in the log
 *        H                       write a signature of the region (`H <ns> <32 hashes>`): one hash per horizontal band
 *        P <file.ppm>            save a picture of the window (to see that the program shows what it should)
 *        F <window|root|none>    set the input focus (to see what a program does when it is not focused)
 *      A script can be empty: then the run only watches for -t seconds.
 * -F   watch the whole screen from before the program starts (#1668): write `R <t0>` at once, then wait for the program's id
 *      in PIDFILE and for its mapped window (`V <ns>`, then the `W` line); times count from the `R`
 * -R   the region (window coordinates) of the signatures `H` and `I`; default the whole window
 * -I   write a signature of the region after frames (at most every 30 ms) as `I <ns> <32 hashes>`
 * -f   focus the window first and put the pointer in it
 * -t   keep watching this many seconds after the last action (default 1)
 *
 * The log (-o), one event per line, times in nanoseconds since the start:
 *   S <ns> <action text>      an action was sent (the time just before the call)
 *   D <ns> <x> <y> <w> <h>    the window was damaged (every rectangle is one line; a frame is some lines close together)
 *   W <id> <x> <y> <w> <h> <t0>  the window that was found, and the CLOCK_MONOTONIC time (ns) of the start of the log
 * Build: cc -O2 -o xrig xrig.c -lX11 -lXdamage -lXtst -lXfixes
 */
#define _DEFAULT_SOURCE
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/Xatom.h>
#include <X11/XKBlib.h>
#include <X11/extensions/Xdamage.h>
#include <X11/extensions/XTest.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <poll.h>

static long long now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (long long)t.tv_sec * 1000000000LL + t.tv_nsec;
}

static Display *dpy;
static Window found;

static int pid_of(Window w) {
    Atom a = XInternAtom(dpy, "_NET_WM_PID", True);
    Atom type;
    int fmt;
    unsigned long n, after;
    unsigned char *data = NULL;
    int pid = -1;
    if (a == None) return -1;
    if (XGetWindowProperty(dpy, w, a, 0, 1, False, XA_CARDINAL, &type, &fmt, &n, &after, &data) == Success && data) {
        if (n == 1 && fmt == 32) pid = (int)*(unsigned long *)data;
        XFree(data);
    }
    return pid;
}

/* depth-first search for a window with the pid that is mapped */
static int any_state;  /* 1: a window that is not mapped (minimised) counts too */

static Window search(Window w, int pid) {
    if (pid_of(w) == pid) {
        XWindowAttributes at;
        if (XGetWindowAttributes(dpy, w, &at) && (at.map_state == IsViewable || any_state) && at.width > 100) return w;
    }
    Window root, parent, *kids = NULL;
    unsigned int n = 0;
    if (!XQueryTree(dpy, w, &root, &parent, &kids, &n)) return 0;
    Window r = 0;
    for (unsigned int i = 0; i < n && !r; i++) r = search(kids[i], pid);
    if (kids) XFree(kids);
    return r;
}

/* the keycode of a keysym; one that no key has gets a spare keycode (the keymap of the display is changed), which costs a
 * few milliseconds, so this is called before the time of the key is taken */
static KeyCode resolve(KeySym ks) {
    KeyCode kc = XKeysymToKeycode(dpy, ks);
    static int spare = 246;
    if (kc) return kc;
    KeySym l[1] = {ks};
    XChangeKeyboardMapping(dpy, spare--, 1, l, 1);
    XSync(dpy, False);
    usleep(30000);
    while (XPending(dpy)) {
        XEvent e;
        XNextEvent(dpy, &e);
        if (e.type == MappingNotify) XRefreshKeyboardMapping(&e.xmapping);
    }
    return XKeysymToKeycode(dpy, ks);
}

/* phase 0: press and release; 1: press only; 2: release only (to see which of the two the program paints for) */
/* 32 hashes (FNV-1a), one per horizontal band of the region of `d`, as one log line */
static void signature(FILE *log, char tag, long long t0, Drawable d, const int *r) {
    Window root_w;
    int x, y;
    unsigned int w, h, border, depth;
    if (!XGetGeometry(dpy, d, &root_w, &x, &y, &w, &h, &border, &depth)) return;
    int rx = r[0], ry = r[1];
    int rw = r[2] > 0 && rx + r[2] < (int)w ? r[2] : (int)w - rx;
    int rh = r[3] > 0 && ry + r[3] < (int)h ? r[3] : (int)h - ry;
    if (rw <= 0 || rh < 32) return;
    long long ts = now_ns() - t0;
    XImage *im = XGetImage(dpy, d, rx, ry, rw, rh, AllPlanes, ZPixmap);
    if (!im) return;
    fprintf(log, "%c %lld", tag, ts);
    for (int b = 0; b < 32; b++) {
        unsigned long long sum = 1469598103934665603ULL;
        for (int row = rh * b / 32; row < rh * (b + 1) / 32; row++) {
            const unsigned char *p = (const unsigned char *)im->data + (size_t)row * im->bytes_per_line;
            for (int i = 0; i < rw * im->bits_per_pixel / 8; i++) sum = (sum ^ p[i]) * 1099511628211ULL;
        }
        fprintf(log, " %llx", sum);
    }
    fprintf(log, "\n");
    XDestroyImage(im);
}

static void key(KeySym ks, unsigned mods, unsigned phase) {
    KeyCode kc = XKeysymToKeycode(dpy, ks);
    int shift = 0;
    if (!kc) {
        fprintf(stderr, "xrig: no key for keysym 0x%lx\n", ks);
        return;
    }
    /* a keysym on the second level of its key needs shift */
    if (XkbKeycodeToKeysym(dpy, kc, 0, 0) != ks && XkbKeycodeToKeysym(dpy, kc, 0, 1) == ks) shift = 1;
    if (shift || (mods & 1)) XTestFakeKeyEvent(dpy, XKeysymToKeycode(dpy, 0xffe1), True, 0);
    if (mods & 2) XTestFakeKeyEvent(dpy, XKeysymToKeycode(dpy, 0xffe3), True, 0);
    if (mods & 4) XTestFakeKeyEvent(dpy, XKeysymToKeycode(dpy, 0xffe9), True, 0);
    if (phase != 2) XTestFakeKeyEvent(dpy, kc, True, 0);
    if (phase != 1) XTestFakeKeyEvent(dpy, kc, False, 0);
    if (mods & 4) XTestFakeKeyEvent(dpy, XKeysymToKeycode(dpy, 0xffe9), False, 0);
    if (mods & 2) XTestFakeKeyEvent(dpy, XKeysymToKeycode(dpy, 0xffe3), False, 0);
    if (shift || (mods & 1)) XTestFakeKeyEvent(dpy, XKeysymToKeycode(dpy, 0xffe1), False, 0);
}

typedef struct {
    long long at_ms;
    char text[160];
} Line;

int main(int argc, char **argv) {
    const char *disp = NULL, *script = NULL, *out = NULL;
    int pid = -1, tail = 1, wait = 60, focus = 0, every_frame = 0;
    const char *pidfile = NULL;
    int region[4] = {0, 0, 0, 0};
    int o;
    while ((o = getopt(argc, argv, "d:p:s:o:t:w:fF:R:I")) != -1) {
        switch (o) {
        case 'd': disp = optarg; break;
        case 'p': pid = atoi(optarg); break;
        case 's': script = optarg; break;
        case 'o': out = optarg; break;
        case 't': tail = atoi(optarg); break;
        case 'w': wait = atoi(optarg); break;
        case 'f': focus = 1; break;
        case 'F': pidfile = optarg; break;
        case 'R':
            if (sscanf(optarg, "%d,%d,%d,%d", &region[0], &region[1], &region[2], &region[3]) != 4) return 2;
            break;
        case 'I': every_frame = 1; break;
        default: return 2;
        }
    }
    if (!out || (pid < 0 && !pidfile)) {
        fprintf(stderr, "usage: xrig -d :N (-p PID | -F pidfile) [-s script] -o out [-t secs] [-w secs] [-f] [-R x,y,w,h] [-I]\n");
        return 2;
    }
    dpy = XOpenDisplay(disp);
    if (!dpy) {
        fprintf(stderr, "xrig: cannot open display\n");
        return 1;
    }
    Window root = DefaultRootWindow(dpy);
    for (int i = 0; i < wait * 10 && !found && !pidfile; i++) {
        found = search(root, pid);
        if (!found && i >= 20) {
            any_state = 1;
            found = search(root, pid);
        }
        if (!found) usleep(100000);
    }
    if (!found && !pidfile) {
        fprintf(stderr, "xrig: no window of pid %d\n", pid);
        return 1;
    }
    int ev_base, err_base;
    if (!XDamageQueryExtension(dpy, &ev_base, &err_base)) {
        fprintf(stderr, "xrig: no Damage extension\n");
        return 1;
    }
    FILE *log = fopen(out, "w");
    if (!log) return 1;
    setvbuf(log, NULL, _IOLBF, 0);
    Window watched = pidfile ? root : found;
    XWindowAttributes at;
    XGetWindowAttributes(dpy, watched, &at);
    Damage dm = XDamageCreate(dpy, watched, XDamageReportRawRectangles);
    (void)dm;
    XSync(dpy, False);

    Line *lines = NULL;
    int nl = 0, cap = 0;
    if (script) {
        FILE *f = fopen(script, "r");
        if (!f) {
            perror("script");
            return 1;
        }
        char buf[256];
        while (fgets(buf, sizeof buf, f)) {
            long long ms;
            int off = 0;
            if (sscanf(buf, "%lld %n", &ms, &off) < 1) continue;
            if (nl == cap) {
                cap = cap ? cap * 2 : 1024;
                lines = realloc(lines, cap * sizeof(Line));
            }
            lines[nl].at_ms = ms;
            snprintf(lines[nl].text, sizeof lines[nl].text, "%s", buf + off);
            lines[nl].text[strcspn(lines[nl].text, "\n")] = 0;
            nl++;
        }
        fclose(f);
    }
    /* a keysym that no key of the keymap has (the umlauts on a US keymap) gets a spare keycode of its own, before the script
     * runs, so that a key costs no remapping at the time it is sent */
    {
        int spare = 250;
        KeySym done[64];
        int nd = 0;
        for (int i = 0; i < nl; i++) {
            if (lines[i].text[0] != 'K') continue;
            unsigned long ks = 0;
            sscanf(lines[i].text + 1, "%lx", &ks);
            int seen = 0;
            for (int j = 0; j < nd; j++) seen |= done[j] == ks;
            if (seen || XKeysymToKeycode(dpy, ks)) continue;
            if (nd < 64 && spare > 200) {
                KeySym l[1] = {ks};
                XChangeKeyboardMapping(dpy, spare--, 1, l, 1);
                done[nd++] = ks;
            }
        }
        if (nd) {
            XSync(dpy, False);
            usleep(500000);
            while (XPending(dpy)) {
                XEvent e;
                XNextEvent(dpy, &e);
                if (e.type == MappingNotify) XRefreshKeyboardMapping(&e.xmapping);
            }
        }
    }
    if (focus) {
        XSetInputFocus(dpy, found, RevertToParent, CurrentTime);
        XTestFakeMotionEvent(dpy, -1, at.x + at.width / 2, at.y + at.height / 2, 0);
        XSync(dpy, False);
    }
    long long t0 = now_ns();
    if (pidfile) {
        fprintf(log, "R %lld\n", t0);
        signature(log, 'H', t0, watched, region);
    } else {
        fprintf(log, "W %lu %d %d %d %d %lld\n", found, at.x, at.y, at.width, at.height, t0);
    }
    int next = 0, dirty = 0;
    long long last_sig = 0;
    long long end_ms = nl ? lines[nl - 1].at_ms + tail * 1000LL : tail * 1000LL;
    for (;;) {
        long long t = (now_ns() - t0) / 1000000;
        /* due actions */
        while (next < nl && lines[next].at_ms <= t) {
            Line *l = &lines[next++];
            char act = l->text[0];
            long long ts = now_ns() - t0;
            if (act == 'K') {
                unsigned long ks = 0;
                unsigned mods = 0, phase = 0;
                sscanf(l->text + 1, "%lx %u %u", &ks, &mods, &phase);
                resolve(ks);
                ts = now_ns() - t0;
                fprintf(log, "S %lld K %lx %u %u\n", ts, ks, mods, phase);
                key(ks, mods, phase);
            } else if (act == 'C' || act == 'M') {
                int x, y;
                sscanf(l->text + 1, "%d %d", &x, &y);
                fprintf(log, "S %lld %c %d %d\n", ts, act, x, y);
                XTestFakeMotionEvent(dpy, -1, at.x + x, at.y + y, 0);
                if (act == 'C') {
                    XTestFakeButtonEvent(dpy, 1, True, 0);
                    XTestFakeButtonEvent(dpy, 1, False, 0);
                }
            } else if (act == 'G') {
                int x1, y1, x2, y2;
                sscanf(l->text + 1, "%d %d %d %d", &x1, &y1, &x2, &y2);
                fprintf(log, "S %lld G %d %d %d %d\n", ts, x1, y1, x2, y2);
                XTestFakeMotionEvent(dpy, -1, at.x + x1, at.y + y1, 0);
                XTestFakeButtonEvent(dpy, 1, True, 0);
                XFlush(dpy);
                for (int i = 1; i <= 12; i++) {
                    usleep(40000);
                    XTestFakeMotionEvent(dpy, -1, at.x + x1 + (x2 - x1) * i / 12, at.y + y1 + (y2 - y1) * i / 12, 0);
                    XFlush(dpy);
                }
                usleep(100000);
                XTestFakeButtonEvent(dpy, 1, False, 0);
            } else if (act == 'W') {
                char d[16] = "";
                int n = 1;
                sscanf(l->text + 1, "%15s %d", d, &n);
                fprintf(log, "S %lld W %s %d\n", ts, d, n);
                for (int i = 0; i < n; i++) {
                    XTestFakeButtonEvent(dpy, d[0] == 'u' ? 4 : 5, True, 0);
                    XTestFakeButtonEvent(dpy, d[0] == 'u' ? 4 : 5, False, 0);
                }
            } else if (act == 'P') {
                char path[128] = "";
                sscanf(l->text + 1, "%127s", path);
                fprintf(log, "S %lld P %s\n", ts, path);
                XImage *im = XGetImage(dpy, found, 0, 0, at.width, at.height, AllPlanes, ZPixmap);
                FILE *pf = im ? fopen(path, "wb") : NULL;
                if (pf) {
                    fprintf(pf, "P6\n%d %d\n255\n", im->width, im->height);
                    for (int y = 0; y < im->height; y++)
                        for (int x = 0; x < im->width; x++) {
                            unsigned long px = XGetPixel(im, x, y);
                            fputc((px >> 16) & 255, pf);
                            fputc((px >> 8) & 255, pf);
                            fputc(px & 255, pf);
                        }
                    fclose(pf);
                }
                if (im) XDestroyImage(im);
            } else if (act == 'H') {
                signature(log, 'H', t0, watched, region);
            } else if (act == 'F') {
                char w[16] = "";
                sscanf(l->text + 1, "%15s", w);
                fprintf(log, "S %lld F %s\n", ts, w);
                Window target = w[0] == 'w' ? found : w[0] == 'r' ? root : None;
                XSetInputFocus(dpy, target, RevertToParent, CurrentTime);
            } else {
                fprintf(log, "S %lld L %s\n", ts, l->text + 1);
            }
            XFlush(dpy);
        }
        if (pidfile && !found) {
            FILE *pf = fopen(pidfile, "r");
            if (pf) {
                if (fscanf(pf, "%d", &pid) != 1) pid = -1;
                fclose(pf);
            }
            if (pid > 0) found = search(root, pid);
            if (found) {
                XWindowAttributes w;
                XGetWindowAttributes(dpy, found, &w);
                fprintf(log, "V %lld\n", now_ns() - t0);
                fprintf(log, "W %lu %d %d %d %d %lld\n", found, w.x, w.y, w.width, w.height, t0);
            }
        }
        if (every_frame && dirty && now_ns() - last_sig >= 30000000LL) {
            signature(log, 'I', t0, watched, region);
            last_sig = now_ns();
            dirty = 0;
        }
        if (t >= end_ms && next >= nl) break;
        long long wait_ms = next < nl ? lines[next].at_ms - t : end_ms - t;
        if (wait_ms > 50) wait_ms = 50;
        if (every_frame && dirty && wait_ms > 30) wait_ms = 30;
        if (wait_ms < 0) wait_ms = 0;
        if (!XPending(dpy)) {
            struct pollfd p = {ConnectionNumber(dpy), POLLIN, 0};
            poll(&p, 1, (int)wait_ms);
        }
        while (XPending(dpy)) {
            XEvent e;
            XNextEvent(dpy, &e);
            long long ts = now_ns() - t0;
            if (e.type == ev_base + XDamageNotify) {
                XDamageNotifyEvent *d = (XDamageNotifyEvent *)&e;
                fprintf(log, "D %lld %d %d %d %d\n", ts, d->area.x, d->area.y, d->area.width, d->area.height);
                XDamageSubtract(dpy, d->damage, None, None);
                dirty = 1;
            }
        }
    }
    if (every_frame && dirty) signature(log, 'I', t0, watched, region);
    fclose(log);
    return 0;
}
