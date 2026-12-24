// Temporary: speed + word error rate of whisper.cpp models on a 2-core CPU, with the app's settings.
#include "whisper.h"
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <map>
#include <random>
#include <sstream>
#include <string>
#include <vector>
#include <algorithm>
using namespace std;
static vector<string> words(const string &s) {
    string t;
    for (char c : s) { if (isalnum((unsigned char)c)) t += tolower(c); else if (c == '\'') {} else t += ' '; }
    istringstream i(t); vector<string> w; string x; while (i >> x) w.push_back(x); return w;
}
static int dist(const vector<string> &a, const vector<string> &b) {
    vector<int> p(b.size() + 1), q(b.size() + 1);
    for (size_t j = 0; j <= b.size(); j++) p[j] = j;
    for (size_t i = 1; i <= a.size(); i++) {
        q[0] = i;
        for (size_t j = 1; j <= b.size(); j++) q[j] = min({p[j] + 1, q[j - 1] + 1, p[j - 1] + (a[i - 1] != b[j - 1])});
        swap(p, q);
    }
    return p[b.size()];
}
int main(int argc, char **argv) {  // model threads flash list window... (window = min seconds)
    whisper_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    auto cp = whisper_context_default_params();
    cp.use_gpu = false; cp.flash_attn = atoi(argv[3]);
    auto *ctx = whisper_init_from_file_with_params(argv[1], cp);
    if (!ctx) return 1;
    int threads = atoi(argv[2]);
    for (int a = 5; a < argc; a++) {
        float minw = atof(argv[a]);
        for (int noisy = 0; noisy < 2; noisy++) {
            ifstream list(argv[4]); string line;
            map<int, vector<double>> t; map<int, pair<int, int>> err;
            while (getline(list, line)) {
                istringstream ls(line); int bucket; string path; ls >> bucket >> path; string ref; getline(ls, ref);
                ifstream f(path, ios::binary); f.seekg(44); vector<int16_t> pcm; int16_t v;
                while (f.read((char *)&v, 2)) pcm.push_back(v);
                vector<float> x(pcm.size()); double e = 0;
                for (size_t i = 0; i < x.size(); i++) { x[i] = pcm[i] / 32768.f; e += x[i] * x[i]; }
                if (noisy) { mt19937 g(7); normal_distribution<float> n(0, sqrt(e / x.size()) * pow(10, -12 / 20.0)); for (auto &s : x) s += n(g); }
                if (x.size() < 17600) x.resize(17600);
                float secs = x.size() / 16000.f;
                auto p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
                p.greedy.best_of = 1; p.n_threads = threads; p.language = "en"; p.no_context = true; p.no_timestamps = true;
                p.single_segment = secs < 30; p.suppress_blank = true; p.temperature = 0; p.temperature_inc = 0;
                p.print_progress = p.print_realtime = p.print_special = p.print_timestamps = false;
                p.max_tokens = int(secs * 12) + 32;
                p.audio_ctx = ceil(min(max(secs + 2, minw), 30.f) * 50);
                auto t0 = chrono::steady_clock::now();
                whisper_full(ctx, p, x.data(), x.size());
                t[bucket].push_back(chrono::duration<double>(chrono::steady_clock::now() - t0).count());
                string out; for (int i = 0; i < whisper_full_n_segments(ctx); i++) out += whisper_full_get_segment_text(ctx, i);
                auto r = words(ref), h = words(out);
                err[bucket].first += dist(r, h); err[bucket].second += r.size();
            }
            const char *m = strrchr(argv[1], '/') + 1;
            printf("%-24s thr %d fa %s win>=%2.0f %s |", m, threads, argv[3], minw, noisy ? "noisy" : "clean");
            int E = 0, N = 0;
            for (auto &[b, v] : t) {
                sort(v.begin(), v.end()); E += err[b].first; N += err[b].second;
                printf(" ~%ds: %.2fs (max %.2f) wer %.1f%% |", b, v[v.size() / 2], v.back(), 100.0 * err[b].first / err[b].second);
            }
            printf(" all wer %.1f%%\n", 100.0 * E / N); fflush(stdout);
        }
    }
}
