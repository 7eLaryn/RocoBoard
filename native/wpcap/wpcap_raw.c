/* wpcap_raw.dll - WinPcap/Npcap API shim backed by Windows raw sockets (SIO_RCVALL).
 * Drop-in replacement for wpcap.dll so apps that use Npcap can capture without
 * installing the Npcap driver. Requires Administrator (raw socket privilege).
 * Build: gcc -shared -O2 -o wpcap.dll wpcap_raw.c -lws2_32 -liphlpapi
 */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <iphlpapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef SIO_RCVALL
#define SIO_RCVALL _WSAIOW(IOC_VENDOR, 1)
#endif
#ifndef RCVALL_ON
#define RCVALL_ON 1
#define RCVALL_OFF 0
#endif

#define PCAP_ERRBUF_SIZE 256
#define PCAP_IF_UP 1
#define PCAP_IF_RUNNING 2
#define DLT_EN10MB 1
#define RING_SLOTS 8192
#define MAX_PKT (65535 + 64)

struct pcap_addr {
    struct pcap_addr *next;
    struct sockaddr *addr;
    struct sockaddr *netmask;
    struct sockaddr *broadaddr;
    struct sockaddr *dstaddr;
};
struct pcap_if {
    struct pcap_if *next;
    char *name;
    char *description;
    struct pcap_addr *addresses;
    unsigned int flags;
};
typedef struct pcap_if pcap_if_t;
typedef struct pcap_addr pcap_addr_t;

struct timeval_compat { long tv_sec; long tv_usec; };
struct pcap_pkthdr {
    struct timeval_compat ts;
    unsigned int caplen;
    unsigned int len;
};

typedef struct pcap pcap_t;

struct pcap {
    SOCKET sock;
    HANDLE thread;
    volatile LONG stop;
    int snaplen;
    int nonblock;
    int read_timeout_ms;
    int datalink;
    char errbuf[PCAP_ERRBUF_SIZE];
    SRWLOCK lock;
    CONDITION_VARIABLE cv;
    unsigned char *slot[RING_SLOTS];
    int slot_len[RING_SLOTS];
    unsigned long long slot_ts[RING_SLOTS];
    volatile LONG head;
    volatile LONG tail;
    volatile LONG recv_cnt;
    volatile LONG drop_cnt;
    struct pcap_pkthdr hdr;
    unsigned char *lastbuf;
    unsigned char *pending_free;
};

static FILE *g_log;
static SRWLOCK g_loglock = SRWLOCK_INIT;
static int g_wsastarted;

static void logline(const char *fmt, ...) {
    char path[MAX_PATH];
    va_list ap;
    if (!g_log) {
        GetModuleFileNameA(NULL, path, MAX_PATH);
        char *p = strrchr(path, '\\');
        if (p) *(p + 1) = 0;
        else path[0] = 0;
        strcat(path, "wpcap_raw.log");
        g_log = fopen(path, "a");
        if (!g_log) return;
    }
    AcquireSRWLockExclusive(&g_loglock);
    va_start(ap, fmt);
    vfprintf(g_log, fmt, ap);
    va_end(ap);
    fputc('\n', g_log);
    fflush(g_log);
    ReleaseSRWLockExclusive(&g_loglock);
}

static void ensure_wsa(void) {
    if (!g_wsastarted) {
        WSADATA w;
        WSAStartup(MAKEWORD(2, 2), &w);
        g_wsastarted = 1;
    }
}

static unsigned long long now_unix_us(void) {
    FILETIME ft;
    ULARGE_INTEGER u;
    GetSystemTimeAsFileTime(&ft);
    u.LowPart = ft.dwLowDateTime;
    u.HighPart = ft.dwHighDateTime;
    return (u.QuadPart - 116444736000000000ULL) / 10ULL;
}

/* ---------- adapter helpers ---------- */

static IP_ADAPTER_ADDRESSES *get_adapters(ULONG *out_size) {
    ULONG size = 16 * 1024;
    IP_ADAPTER_ADDRESSES *buf = NULL;
    for (int i = 0; i < 3; i++) {
        free(buf);
        buf = (IP_ADAPTER_ADDRESSES *)malloc(size);
        if (!buf) return NULL;
        ULONG ret = GetAdaptersAddresses(AF_UNSPEC,
            GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
            NULL, buf, &size);
        if (ret == NO_ERROR) { *out_size = size; return buf; }
        if (ret != ERROR_BUFFER_OVERFLOW) { free(buf); return NULL; }
    }
    free(buf);
    return NULL;
}

static int adapter_ipv4(IP_ADAPTER_ADDRESSES *a, struct sockaddr_in *out) {
    for (IP_ADAPTER_UNICAST_ADDRESS *u = a->FirstUnicastAddress; u; u = u->Next) {
        if (u->Address.lpSockaddr && u->Address.lpSockaddr->sa_family == AF_INET) {
            memcpy(out, u->Address.lpSockaddr, sizeof(*out));
            return 1;
        }
    }
    return 0;
}

static int adapter_ipv6(IP_ADAPTER_ADDRESSES *a, struct sockaddr_in6 *out) {
    for (IP_ADAPTER_UNICAST_ADDRESS *u = a->FirstUnicastAddress; u; u = u->Next) {
        if (u->Address.lpSockaddr && u->Address.lpSockaddr->sa_family == AF_INET6) {
            memcpy(out, u->Address.lpSockaddr, sizeof(*out));
            return 1;
        }
    }
    return 0;
}

/* device name format: \\.\rpcap_<ifindex>  */
static DWORD parse_ifindex(const char *dev) {
    const char *p = strstr(dev, "rpcap_");
    if (!p) return 0;
    return (DWORD)strtoul(p + 6, NULL, 10);
}

static DWORD default_route_ifindex(void) {
    MIB_IPFORWARDROW row;
    if (GetBestRoute(inet_addr("114.114.114.114"), 0, &row) == NO_ERROR)
        return row.dwForwardIfIndex;
    return 0;
}

static IP_ADAPTER_ADDRESSES *find_adapter(DWORD idx) {
    ULONG sz;
    IP_ADAPTER_ADDRESSES *buf = get_adapters(&sz);
    if (!buf) return NULL;
    for (IP_ADAPTER_ADDRESSES *a = buf; a; a = a->Next) {
        if (a->IfIndex == idx || a->Ipv6IfIndex == idx) return buf;
    }
    free(buf);
    return NULL;
}

static char *dupstr(const char *s) {
    size_t n = strlen(s) + 1;
    char *r = (char *)malloc(n);
    if (r) memcpy(r, s, n);
    return r;
}

static char *w2u(const WCHAR *w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    if (n <= 0) return dupstr("");
    char *r = (char *)malloc(n);
    if (!r) return NULL;
    WideCharToMultiByte(CP_UTF8, 0, w, -1, r, n, NULL, NULL);
    return r;
}

/* ---------- findalldevs ---------- */

__declspec(dllexport) int pcap_findalldevs(pcap_if_t **alldevs, char *errbuf) {
    ULONG sz = 0;
    IP_ADAPTER_ADDRESSES *buf;
    pcap_if_t *head = NULL, *tail = NULL;
    DWORD def_if;

    if (alldevs) *alldevs = NULL;
    buf = get_adapters(&sz);
    if (!buf) {
        if (errbuf) strcpy(errbuf, "GetAdaptersAddresses failed");
        return -1;
    }
    /* 把默认路由网卡排到最前：新版工具箱的「自动（推荐）」默认取第一张 */
    def_if = default_route_ifindex();

    for (IP_ADAPTER_ADDRESSES *a = buf; a; a = a->Next) {
        if (a->IfType == IF_TYPE_SOFTWARE_LOOPBACK) continue;
        struct sockaddr_in sin;
        struct sockaddr_in6 sin6;
        int has4 = adapter_ipv4(a, &sin);
        int has6 = !has4 && adapter_ipv6(a, &sin6);
        if (!has4 && !has6) continue;
        if (a->OperStatus != IfOperStatusUp) { if (!has4) continue; }

        pcap_if_t *dev = (pcap_if_t *)calloc(1, sizeof(*dev));
        if (!dev) break;
        char namebuf[128];
        sprintf(namebuf, "\\\\.\\rpcap_%lu", (unsigned long)a->IfIndex);
        dev->name = dupstr(namebuf);

        char descbuf[512];
        char *friendly = w2u(a->FriendlyName);
        if (has4) {
            char ipbuf[64];
            InetNtopA(AF_INET, &sin.sin_addr, ipbuf, sizeof(ipbuf));
            sprintf(descbuf, "%s (%s) [raw-socket]", friendly, ipbuf);
        } else {
            char ipbuf[128];
            InetNtopA(AF_INET6, &sin6.sin6_addr, ipbuf, sizeof(ipbuf));
            sprintf(descbuf, "%s (%s) [raw-socket]", friendly, ipbuf);
        }
        free(friendly);
        dev->description = dupstr(descbuf);
        dev->flags = PCAP_IF_UP;
        if (a->OperStatus == IfOperStatusUp) dev->flags |= PCAP_IF_RUNNING;

        /* addresses */
        for (IP_ADAPTER_UNICAST_ADDRESS *u = a->FirstUnicastAddress; u; u = u->Next) {
            if (!u->Address.lpSockaddr) continue;
            int fam = u->Address.lpSockaddr->sa_family;
            if (fam != AF_INET && fam != AF_INET6) continue;
            pcap_addr_t *pa = (pcap_addr_t *)calloc(1, sizeof(*pa));
            if (!pa) continue;
            int alen = (fam == AF_INET) ? (int)sizeof(struct sockaddr_in) : (int)sizeof(struct sockaddr_in6);
            pa->addr = (struct sockaddr *)malloc(alen);
            if (pa->addr) memcpy(pa->addr, u->Address.lpSockaddr, alen);
            dev->addresses = pa;
            /* only first address is exposed; enough for app display */
            break;
        }

        if (def_if && a->IfIndex == def_if) {
            dev->next = head;
            head = dev;
            if (!tail) tail = dev;
        } else if (!head) { head = dev; tail = dev; }
        else { tail->next = dev; tail = dev; }
    }

    free(buf);
    if (!head) {
        if (errbuf) strcpy(errbuf, "no usable adapter found");
        return -1;
    }
    if (alldevs) *alldevs = head;
    return 0;
}

__declspec(dllexport) void pcap_freealldevs(pcap_if_t *d) {
    while (d) {
        pcap_if_t *n = d->next;
        free(d->name);
        free(d->description);
        pcap_addr_t *pa = d->addresses;
        while (pa) {
            pcap_addr_t *pn = pa->next;
            free(pa->addr); free(pa->netmask); free(pa->broadaddr); free(pa->dstaddr);
            free(pa);
            pa = pn;
        }
        free(d);
        d = n;
    }
}

/* ---------- capture ---------- */

static void push_packet(pcap_t *p, const unsigned char *data, int len, unsigned long long ts) {
    AcquireSRWLockExclusive(&p->lock);
    LONG next = (p->head + 1) % RING_SLOTS;
    if (next == p->tail) {
        LONG nt = (p->tail + 1) % RING_SLOTS;
        free(p->slot[p->tail]);
        p->slot[p->tail] = NULL;
        p->tail = nt;
        p->drop_cnt++;
    }
    unsigned char *cp = (unsigned char *)malloc(len);
    if (cp) {
        memcpy(cp, data, len);
        p->slot[p->head] = cp;
        p->slot_len[p->head] = len;
        p->slot_ts[p->head] = ts;
        p->head = next;
        p->recv_cnt++;
        WakeAllConditionVariable(&p->cv);
    }
    ReleaseSRWLockExclusive(&p->lock);
}

/* Optional offline feed: set WPCAP_RAW_PCAP=<file.pcap> to replay a capture through
 * the WinPcap API (no admin rights, no NIC needed). */
static DWORD WINAPI replay_thread(LPVOID arg) {
    pcap_t *p = (pcap_t *)arg;
    const char *path = getenv("WPCAP_RAW_PCAP");
    unsigned char gh[24], ph[16];
    unsigned int magic, lt;
    int swapped = 0;
    FILE *f;
    if (!path) return 0;
    f = fopen(path, "rb");
    if (!f) { logline("replay: cannot open %s", path); return 0; }
    if (fread(gh, 1, 24, f) != 24) { fclose(f); return 0; }
    memcpy(&magic, gh, 4);
    if (magic == 0xd4c3b2a1u) swapped = 1;
    else if (magic != 0xa1b2c3d4u) { logline("replay: unsupported magic %08x", magic); fclose(f); return 0; }
    memcpy(&lt, gh + 20, 4);
    if (swapped) lt = _byteswap_ulong(lt);
    logline("replay: %s linktype=%u", path, lt);
    while (!InterlockedCompareExchange(&p->stop, 1, 1)) {
        unsigned int tv_s, tv_u, incl, orig;
        unsigned char *buf;
        int v;
        if (fread(ph, 1, 16, f) != 16) break;
        memcpy(&tv_s, ph, 4); memcpy(&tv_u, ph + 4, 4);
        memcpy(&incl, ph + 8, 4); memcpy(&orig, ph + 12, 4);
        (void)orig;
        if (swapped) {
            tv_s = _byteswap_ulong(tv_s); tv_u = _byteswap_ulong(tv_u);
            incl = _byteswap_ulong(incl); orig = _byteswap_ulong(orig);
        }
        if (incl > 262144) break;
        buf = (unsigned char *)malloc(incl + 14);
        if (!buf) break;
        if (fread(buf + 14, 1, incl, f) != incl) { free(buf); break; }
        v = (incl > 0) ? (buf[14] >> 4) : 4;
        if (lt == 1) {
            push_packet(p, buf + 14, (int)incl, (unsigned long long)tv_s * 1000000ULL + tv_u);
        } else {
            memset(buf, 0, 14);
            if (v == 6) { buf[12] = 0x86; buf[13] = 0xDD; } else { buf[12] = 0x08; buf[13] = 0x00; }
            push_packet(p, buf, (int)incl + 14, (unsigned long long)tv_s * 1000000ULL + tv_u);
        }
        free(buf);
        Sleep(1);
    }
    fclose(f);
    logline("replay: done (%ld packets)", (long)p->recv_cnt);
    return 0;
}

static DWORD WINAPI reader_thread(LPVOID arg) {
    pcap_t *p = (pcap_t *)arg;
    unsigned char *buf = (unsigned char *)malloc(MAX_PKT);
    if (!buf) return 0;
    while (!InterlockedCompareExchange(&p->stop, 1, 1)) {
        int n = recv(p->sock, (char *)buf, MAX_PKT - 64, 0);
        if (n <= 0) {
            int e = WSAGetLastError();
            if (e == WSAEINTR || e == WSAENOTSOCK || e == WSAECONNRESET) break;
            if (e == WSAEWOULDBLOCK) { Sleep(1); continue; }
            break;
        }
        unsigned long long ts = now_unix_us();
        {
            static unsigned long long last_log;
            if (ts - last_log > 2000000ULL) {
                last_log = ts;
                logline("capture recv=%ld drop=%ld", (long)p->recv_cnt, (long)p->drop_cnt);
            }
        }
        AcquireSRWLockExclusive(&p->lock);
        LONG head = p->head;
        LONG next = (head + 1) % RING_SLOTS;
        if (next == p->tail) {
            /* ring full: drop oldest */
            LONG nt = (p->tail + 1) % RING_SLOTS;
            free(p->slot[p->tail]);
            p->slot[p->tail] = NULL;
            p->tail = nt;
            p->drop_cnt++;
        }
        unsigned char *cp = (unsigned char *)malloc(n + 14);
        if (cp) {
            memset(cp, 0, 14);
            if (n > 0) {
                int v = buf[0] >> 4;
                if (v == 6) { cp[12] = 0x86; cp[13] = 0xDD; }
                else { cp[12] = 0x08; cp[13] = 0x00; }
            }
            memcpy(cp + 14, buf, n);
            p->slot[p->head] = cp;
            p->slot_len[p->head] = n + 14;
            p->slot_ts[p->head] = ts;
            p->head = next;
            p->recv_cnt++;
            WakeAllConditionVariable(&p->cv);
        }
        ReleaseSRWLockExclusive(&p->lock);
    }
    free(buf);
    return 0;
}

__declspec(dllexport) pcap_t *pcap_open_live(const char *dev, int snaplen, int promisc, int to_ms, char *errbuf) {
    DWORD ifidx = parse_ifindex(dev ? dev : "");
    struct sockaddr_in sin;
    int use_v6 = 0;
    struct sockaddr_in6 sin6;

    if (!errbuf) errbuf = (char *)"";
    errbuf[0] = 0;
    if (!ifidx) {
        strcpy(errbuf, "wpcap_raw: bad device name (expected \\\\.\\rpcap_<index>)");
        return NULL;
    }
    ensure_wsa();

    /* offline feed mode (no admin needed) */
    if (getenv("WPCAP_RAW_PCAP")) {
        pcap_t *fp = (pcap_t *)calloc(1, sizeof(pcap_t));
        if (!fp) { strcpy(errbuf, "wpcap_raw: out of memory"); return NULL; }
        fp->sock = INVALID_SOCKET;
        fp->snaplen = snaplen > 0 ? snaplen : 262144;
        fp->read_timeout_ms = to_ms > 0 ? to_ms : 1000;
        fp->datalink = DLT_EN10MB;
        InitializeSRWLock(&fp->lock);
        InitializeConditionVariable(&fp->cv);
        fp->thread = CreateThread(NULL, 0, replay_thread, fp, 0, NULL);
        logline("open_live(feed) dev=%s", dev);
        return fp;
    }

    /* find target address */
    {
        ULONG sz = 0;
        IP_ADAPTER_ADDRESSES *ab = get_adapters(&sz);
        if (!ab) { strcpy(errbuf, "wpcap_raw: enumerate adapters failed"); return NULL; }
        IP_ADAPTER_ADDRESSES *found = NULL;
        for (IP_ADAPTER_ADDRESSES *a = ab; a; a = a->Next) {
            if (a->IfIndex == ifidx || a->Ipv6IfIndex == ifidx) { found = a; break; }
        }
        if (!found) { free(ab); strcpy(errbuf, "wpcap_raw: adapter not found"); return NULL; }
        if (!adapter_ipv4(found, &sin)) {
            if (adapter_ipv6(found, &sin6)) use_v6 = 1;
            else { free(ab); strcpy(errbuf, "wpcap_raw: adapter has no usable address"); return NULL; }
        }
        free(ab);
    }

    int fam = use_v6 ? AF_INET6 : AF_INET;
    SOCKET s = socket(fam, SOCK_RAW, IPPROTO_IP);
    if (s == INVALID_SOCKET) {
        sprintf(errbuf, "wpcap_raw: raw socket failed (WinError %d, needs Administrator)", WSAGetLastError());
        return NULL;
    }

    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, (const char *)&one, sizeof(one));

    if (use_v6) {
        sin6.sin6_port = 0;
        if (bind(s, (struct sockaddr *)&sin6, sizeof(sin6)) != 0) {
            sprintf(errbuf, "wpcap_raw: bind failed (%d)", WSAGetLastError());
            closesocket(s);
            return NULL;
        }
    } else {
        sin.sin_port = 0;
        if (bind(s, (struct sockaddr *)&sin, sizeof(sin)) != 0) {
            sprintf(errbuf, "wpcap_raw: bind failed (%d)", WSAGetLastError());
            closesocket(s);
            return NULL;
        }
    }

    int rcvbuf = 8 * 1024 * 1024;
    setsockopt(s, SOL_SOCKET, SO_RCVBUF, (const char *)&rcvbuf, sizeof(rcvbuf));

    /* promiscuous / receive all */
    int opt = RCVALL_ON;
    DWORD bytes = 0;
    if (WSAIoctl(s, SIO_RCVALL, &opt, sizeof(opt), NULL, 0, &bytes, NULL, NULL) != 0) {
        int e = WSAGetLastError();
        sprintf(errbuf, "wpcap_raw: SIO_RCVALL failed (WinError %d, needs Administrator)", e);
        closesocket(s);
        return NULL;
    }

    pcap_t *p = (pcap_t *)calloc(1, sizeof(pcap_t));
    if (!p) { closesocket(s); strcpy(errbuf, "wpcap_raw: out of memory"); return NULL; }
    p->sock = s;
    p->snaplen = snaplen > 0 ? snaplen : 262144;
    p->read_timeout_ms = to_ms > 0 ? to_ms : 1000;
    p->datalink = DLT_EN10MB;
    p->stop = 0;
    p->nonblock = 0;
    InitializeSRWLock(&p->lock);
    InitializeConditionVariable(&p->cv);

    p->thread = CreateThread(NULL, 0, reader_thread, p, 0, NULL);
    if (!p->thread) {
        closesocket(s);
        free(p);
        strcpy(errbuf, "wpcap_raw: cannot start reader thread");
        return NULL;
    }
    {
        char ipb[64] = "";
        if (use_v6) InetNtopA(AF_INET6, &sin6.sin6_addr, ipb, sizeof(ipb));
        else InetNtopA(AF_INET, &sin.sin_addr, ipb, sizeof(ipb));
        logline("open_live dev=%s promisc=%d to=%d bind=%s -> ok", dev, promisc, to_ms, ipb);
    }
    return p;
}

__declspec(dllexport) void pcap_close(pcap_t *p) {
    if (!p) return;
    InterlockedExchange(&p->stop, 1);
    if (p->sock != INVALID_SOCKET) {
        shutdown(p->sock, SD_BOTH);
        closesocket(p->sock);
        p->sock = INVALID_SOCKET;
    }
    if (p->thread) {
        WaitForSingleObject(p->thread, 3000);
        CloseHandle(p->thread);
    }
    for (int i = 0; i < RING_SLOTS; i++) free(p->slot[i]);
    if (p->lastbuf) free(p->lastbuf);
    free(p);
    logline("close (recv=%ld drop=%ld)", (long)p->recv_cnt, (long)p->drop_cnt);
}

__declspec(dllexport) int pcap_next_ex(pcap_t *p, struct pcap_pkthdr **hdr, const unsigned char **data) {
    if (!p) return -1;
    for (;;) {
        AcquireSRWLockExclusive(&p->lock);
        if (p->tail != p->head) {
            unsigned char *pkt = p->slot[p->tail];
            int len = p->slot_len[p->tail];
            unsigned long long ts = p->slot_ts[p->tail];
            p->slot[p->tail] = NULL;
            p->tail = (p->tail + 1) % RING_SLOTS;
            ReleaseSRWLockExclusive(&p->lock);

            p->hdr.ts.tv_sec = (long)(ts / 1000000ULL);
            p->hdr.ts.tv_usec = (long)(ts % 1000000ULL);
            p->hdr.caplen = (unsigned int)len;
            p->hdr.len = (unsigned int)len;
            if (hdr) *hdr = &p->hdr;
            if (data) *data = pkt;
            if (p->lastbuf) free(p->lastbuf);
            p->lastbuf = pkt;
            return 1;
        }
        if (p->nonblock) { ReleaseSRWLockExclusive(&p->lock); return 0; }
        if (InterlockedCompareExchange(&p->stop, 1, 1)) { ReleaseSRWLockExclusive(&p->lock); return -1; }
        BOOL ok = SleepConditionVariableSRW(&p->cv, &p->lock, p->read_timeout_ms, 0);
        ReleaseSRWLockExclusive(&p->lock);
        if (!ok) return 0; /* timeout */
    }
}

__declspec(dllexport) const unsigned char *pcap_next(pcap_t *p, struct pcap_pkthdr *hdr) {
    struct pcap_pkthdr *h = NULL;
    const unsigned char *d = NULL;
    int r = pcap_next_ex(p, &h, &d);
    if (r != 1) return NULL;
    if (hdr) *hdr = *h;
    return d;
}

__declspec(dllexport) int pcap_datalink(pcap_t *p) { return p ? p->datalink : DLT_EN10MB; }
__declspec(dllexport) int pcap_snapshot(pcap_t *p) { return p ? p->snaplen : 0; }

__declspec(dllexport) int pcap_setnonblock(pcap_t *p, int nb, char *errbuf) {
    if (!p) return -1;
    p->nonblock = nb;
    if (errbuf) errbuf[0] = 0;
    return 0;
}
__declspec(dllexport) int pcap_getnonblock(pcap_t *p, char *errbuf) {
    if (errbuf) errbuf[0] = 0;
    return p ? p->nonblock : 0;
}

__declspec(dllexport) int pcap_stats(pcap_t *p, void *s) {
    if (!p || !s) return -1;
    unsigned int *v = (unsigned int *)s;
    v[0] = (unsigned int)p->recv_cnt;
    v[1] = (unsigned int)p->drop_cnt;
    v[2] = 0;
    return 0;
}

__declspec(dllexport) char *pcap_geterr(pcap_t *p) {
    return p ? p->errbuf : (char *)"wpcap_raw: null handle";
}

__declspec(dllexport) int pcap_get_selectable_fd(pcap_t *p) { (void)p; return -1; }

__declspec(dllexport) int pcap_compile(pcap_t *p, void *fp, const char *str, int opt, unsigned int mask) {
    (void)p; (void)opt; (void)mask;
    if (fp) {
        /* caller hands us a bpf_program struct; keep it empty but valid */
        unsigned int *prog = (unsigned int *)fp;
        prog[0] = 0; prog[1] = 0;
    }
    logline("compile filter ignored: %s", str ? str : "");
    return 0;
}
__declspec(dllexport) int pcap_setfilter(pcap_t *p, void *fp) { (void)p; (void)fp; return 0; }
__declspec(dllexport) void pcap_freecode(void *fp) { (void)fp; }
__declspec(dllexport) int pcap_offline_filter(void *fp, void *h, const unsigned char *d) {
    (void)fp; (void)h; (void)d; return 1;
}

static volatile LONG g_break;
__declspec(dllexport) int pcap_loop(pcap_t *p, int cnt, void (*cb)(unsigned char *, const struct pcap_pkthdr *, const unsigned char *), unsigned char *user) {
    int n = 0;
    struct pcap_pkthdr *h = NULL;
    const unsigned char *d = NULL;
    g_break = 0;
    while (!g_break && (cnt <= 0 || n < cnt)) {
        int r = pcap_next_ex(p, &h, &d);
        if (r == 1) { if (cb) cb(user, h, d); n++; free(h); h = NULL; }
        else if (r == 0) continue;
        else return r;
    }
    return n;
}
__declspec(dllexport) int pcap_dispatch(pcap_t *p, int cnt, void (*cb)(unsigned char *, const struct pcap_pkthdr *, const unsigned char *), unsigned char *user) {
    return pcap_loop(p, cnt, cb, user);
}
__declspec(dllexport) void pcap_breakloop(pcap_t *p) { (void)p; g_break = 1; }

__declspec(dllexport) const char *pcap_lib_version(void) {
    return "Npcap version 1.90 (wpcap_raw raw-socket bridge)";
}
__declspec(dllexport) char *pcap_lookupdev(char *errbuf) { if (errbuf) errbuf[0] = 0; return NULL; }
__declspec(dllexport) int pcap_lookupnet(const char *dev, unsigned int *net, unsigned int *mask, char *errbuf) {
    (void)dev;
    if (net) *net = 0;
    if (mask) *mask = 0;
    if (errbuf) errbuf[0] = 0;
    return 0;
}
__declspec(dllexport) int pcap_setdirection(pcap_t *p, int d) { (void)p; (void)d; return 0; }
__declspec(dllexport) int pcap_setmintocopy(pcap_t *p, int sz) { (void)p; (void)sz; return 0; }
__declspec(dllexport) HANDLE pcap_getevent(pcap_t *p) { (void)p; return NULL; }
__declspec(dllexport) int pcap_sendpacket(pcap_t *p, const unsigned char *buf, int size) {
    (void)p; (void)buf; (void)size; return -1;
}
__declspec(dllexport) int pcap_inject(pcap_t *p, const void *buf, size_t size) {
    (void)p; (void)buf; (void)size; return -1;
}
__declspec(dllexport) void *pcap_open_offline(const char *f, char *errbuf) {
    (void)f; if (errbuf) strcpy(errbuf, "wpcap_raw: offline not supported"); return NULL;
}
__declspec(dllexport) void *pcap_create(const char *src, char *errbuf) {
    (void)src; if (errbuf) strcpy(errbuf, "wpcap_raw: pcap_create not supported"); return NULL;
}
__declspec(dllexport) int pcap_activate(pcap_t *p) { (void)p; return -1; }
__declspec(dllexport) int pcap_set_snaplen(pcap_t *p, int v) { (void)p; (void)v; return 0; }
__declspec(dllexport) int pcap_set_promisc(pcap_t *p, int v) { (void)p; (void)v; return 0; }
__declspec(dllexport) int pcap_set_timeout(pcap_t *p, int v) { (void)p; (void)v; return 0; }
__declspec(dllexport) int pcap_set_buffer_size(pcap_t *p, int v) { (void)p; (void)v; return 0; }
__declspec(dllexport) int pcap_set_immediate_mode(pcap_t *p, int v) { (void)p; (void)v; return 0; }

BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID r) {
    (void)h; (void)r;
    if (reason == DLL_PROCESS_ATTACH) logline("=== loaded (wpcap_raw bridge) ===");
    return TRUE;
}
