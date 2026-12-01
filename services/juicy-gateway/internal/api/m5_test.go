package api

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"
)

func TestAnalysisAndVUEndpoints(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	waveform := make([]any, 64)
	for i := range waveform {
		waveform[i] = float64(i) / 63
	}
	daemon.SetResponse("get_analysis", map[string]any{
		"path": "/music/a.wav", "key": "Am", "estimated_bpm": 128.5,
		"energy": 0.75, "waveform": waveform, "waveform_source": "analysis",
		"analysis": "ok",
	})
	daemon.SetResponse("status", map[string]any{
		"product": "juicy-spicy",
		"decks": []any{
			map[string]any{"id": 1, "vu": []any{0.25, 0.5}},
			map[string]any{"id": 2, "vu": []any{0.75, 1}},
		},
	})
	client := httpServer.Client()

	status, body, raw := m4Request(t, client, http.MethodGet,
		httpServer.URL+"/analysis?path="+url.QueryEscape("/music/a.wav"), "", nil)
	if status != http.StatusOK || len(body) != 5 || body["key"] != "Am" ||
		body["estimated_bpm"] != 128.5 || body["energy"] != 0.75 ||
		body["waveform_source"] != "analysis" {
		t.Fatalf("/analysis inesperado: %d %s", status, raw)
	}
	got, ok := body["waveform"].([]any)
	if !ok || len(got) != len(waveform) {
		t.Fatalf("/analysis waveform inesperado: %s", raw)
	}
	for i := range waveform {
		if got[i] != waveform[i] {
			t.Fatalf("/analysis waveform[%d]=%v, esperaba %v: %s", i, got[i], waveform[i], raw)
		}
	}
	calls := daemon.Calls()
	last := calls[len(calls)-1]
	if last.Method != "get_analysis" || !strings.Contains(string(last.Params), `"path":"/music/a.wav"`) {
		t.Fatalf("get_analysis no recibió path: %+v", last)
	}

	// Pista no WAV: el daemon declara waveform:null y origen metadata; el
	// gateway lo reenvía sin reinterpretarlo.
	daemon.SetResponse("get_analysis", map[string]any{
		"key": "C", "estimated_bpm": 120, "energy": 0.4,
		"waveform": nil, "waveform_source": "metadata",
	})
	status, body, raw = m4Request(t, client, http.MethodGet,
		httpServer.URL+"/analysis?path="+url.QueryEscape("/music/b.mp3"), "", nil)
	if status != http.StatusOK || len(body) != 5 || body["waveform"] != nil ||
		body["waveform_source"] != "metadata" {
		t.Fatalf("/analysis no WAV inesperado: %d %s", status, raw)
	}

	status, body, raw = m4Request(t, client, http.MethodGet, httpServer.URL+"/vu?deck=2", "", nil)
	if status != http.StatusOK || body["deck"] != float64(2) {
		t.Fatalf("/vu inesperado: %d %s", status, raw)
	}
	vu, ok := body["vu"].([]any)
	if !ok || len(vu) != 2 || vu[0] != 0.75 || vu[1] != 1.0 {
		t.Fatalf("vu inesperado: %s", raw)
	}
	calls = daemon.Calls()
	last = calls[len(calls)-1]
	if last.Method != "status" {
		t.Fatalf("/vu debe leer status, encontró %s", last.Method)
	}
}

func TestAnalysisAndVUEndpointErrors(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetError("get_analysis", "análisis roto")
	client := httpServer.Client()

	for _, tc := range []struct {
		method, target string
		status         int
	}{
		{http.MethodPost, "/analysis?path=/a.wav", http.StatusMethodNotAllowed},
		{http.MethodPost, "/vu?deck=1", http.StatusMethodNotAllowed},
		{http.MethodGet, "/analysis", http.StatusBadRequest},
		{http.MethodGet, "/analysis?path=%20%20", http.StatusBadRequest},
		{http.MethodGet, "/analysis?path=" + strings.Repeat("x", 5000), http.StatusBadRequest},
		{http.MethodGet, "/vu", http.StatusBadRequest},
		{http.MethodGet, "/vu?deck=3", http.StatusBadRequest},
		{http.MethodGet, "/vu?deck=abc", http.StatusBadRequest},
		{http.MethodGet, "/analysis?path=/a.wav", http.StatusBadGateway},
		{http.MethodGet, "/vu?deck=1", http.StatusBadGateway}, // status sin vu
	} {
		status, decoded, _ := m4Request(t, client, tc.method, httpServer.URL+tc.target, "", nil)
		if status != tc.status {
			t.Fatalf("%s %s: esperaba %d, obtuve %d (%v)", tc.method, tc.target, tc.status, status, decoded)
		}
		if (status == http.StatusBadRequest || status == http.StatusBadGateway) && decoded["ok"] != false {
			t.Fatalf("%s %s: error sin ok:false: %v", tc.method, tc.target, decoded)
		}
	}
}

func TestAnalysisAndVUUnreachableDaemon(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	fixture.Close()

	for _, target := range []string{"/analysis?path=/a.wav", "/vu?deck=1"} {
		status, _, _ := m4Request(t, httpServer.Client(), http.MethodGet, httpServer.URL+target, "", nil)
		if status != http.StatusBadGateway {
			t.Fatalf("%s con daemon caído debería devolver 502, obtuve %d", target, status)
		}
	}
}

func TestM5EndpointsOnlyLocalOrigins(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetResponse("get_analysis", map[string]any{"key": "C", "estimated_bpm": 120, "energy": 0.4})
	daemon.SetResponse("status", map[string]any{"vu": []any{0.1, 0.2}})

	for _, target := range []string{"/analysis?path=/a.wav", "/vu?deck=1"} {
		status, body, raw := m4Request(t, httpServer.Client(), http.MethodGet, httpServer.URL+target, "",
			map[string]string{"Origin": "http://localhost:3000"})
		if status != http.StatusOK {
			t.Fatalf("origen local bloqueado en %s: %d %s", target, status, raw)
		}
		if target == "/analysis?path=/a.wav" &&
			(len(body) != 5 || body["waveform"] != nil || body["waveform_source"] != nil) {
			t.Fatalf("/analysis con campos ausentes inesperado: %s", raw)
		}
		req, _ := http.NewRequest(http.MethodGet, httpServer.URL+target, nil)
		req.Header.Set("Origin", "https://evil.example")
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		if resp.StatusCode != http.StatusForbidden || resp.Header.Get("Access-Control-Allow-Origin") != "" {
			t.Fatalf("origen remoto permitido en %s: %d %q", target, resp.StatusCode, resp.Header.Get("Access-Control-Allow-Origin"))
		}
		resp.Body.Close()
	}
}

func TestLibrarySearchEndpoint(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetResponse("db_query", map[string]any{
		"tracks": []any{map[string]any{"path": "/music/a.mp3"}, map[string]any{"path": "/music/b.mp3"}},
		"count":  2,
	})
	client := httpServer.Client()

	status, body, raw := m4Request(t, client, http.MethodGet,
		httpServer.URL+"/library/search?q=Ada&folder="+url.QueryEscape("/music"), "", nil)
	if status != http.StatusOK || body["count"] != float64(2) || len(body["tracks"].([]any)) != 2 {
		t.Fatalf("/library/search inesperado: %d %s", status, raw)
	}
	calls := daemon.Calls()
	last := calls[len(calls)-1]
	if last.Method != "db_query" {
		t.Fatalf("no se reenvió db_query: %+v", last)
	}
	for _, fragment := range []string{`"search":"Ada"`, `"folder_path":"/music"`} {
		if !strings.Contains(string(last.Params), fragment) {
			t.Fatalf("falta %s en los parámetros: %s", fragment, last.Params)
		}
	}

	// Sin carpeta: solo filters.search, y una lista plana se normaliza.
	before := len(daemon.Calls())
	daemon.SetResponse("db_query", []any{map[string]any{"path": "/music/c.mp3"}})
	status, body, raw = m4Request(t, client, http.MethodGet, httpServer.URL+"/library/search?q=Chill", "", nil)
	if status != http.StatusOK || body["count"] != float64(1) || len(body["tracks"].([]any)) != 1 {
		t.Fatalf("/library/search con lista plana inesperado: %d %s", status, raw)
	}
	params := string(daemon.Calls()[before].Params)
	if !strings.Contains(params, `"search":"Chill"`) || strings.Contains(params, `"folder_path"`) {
		t.Fatalf("parámetros inesperados: %s", params)
	}
}

func TestLibrarySearchEndpointErrors(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetError("db_query", "consulta rota")
	client := httpServer.Client()

	for _, tc := range []struct {
		method, target string
		status         int
	}{
		{http.MethodPost, "/library/search?q=Ada", http.StatusMethodNotAllowed},
		{http.MethodGet, "/library/search", http.StatusBadRequest},
		{http.MethodGet, "/library/search?q=%20%20", http.StatusBadRequest},
		{http.MethodGet, "/library/search?q=" + strings.Repeat("x", 5000), http.StatusBadRequest},
		{http.MethodGet, "/library/search?q=Ada&folder=" + strings.Repeat("x", 5000), http.StatusBadRequest},
		{http.MethodGet, "/library/search?q=Ada", http.StatusBadGateway},
	} {
		status, decoded, _ := m4Request(t, client, tc.method, httpServer.URL+tc.target, "", nil)
		if status != tc.status {
			t.Fatalf("%s %s: esperaba %d, obtuve %d (%v)", tc.method, tc.target, tc.status, status, decoded)
		}
		if (status == http.StatusBadRequest || status == http.StatusBadGateway) && decoded["ok"] != false {
			t.Fatalf("%s %s: error sin ok:false: %v", tc.method, tc.target, decoded)
		}
	}

	// CORS localhost en la ruta nueva.
	status, _, raw := m4Request(t, client, http.MethodGet, httpServer.URL+"/library/search?q=Ada", "",
		map[string]string{"Origin": "http://localhost:3000"})
	if status != http.StatusOK && status != http.StatusBadGateway {
		t.Fatalf("origen local bloqueado en /library/search: %d %s", status, raw)
	}
	req, _ := http.NewRequest(http.MethodGet, httpServer.URL+"/library/search?q=Ada", nil)
	req.Header.Set("Origin", "https://evil.example")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusForbidden || resp.Header.Get("Access-Control-Allow-Origin") != "" {
		t.Fatalf("origen remoto permitido en /library/search: %d %q", resp.StatusCode, resp.Header.Get("Access-Control-Allow-Origin"))
	}
}

func TestWebSocketForwardsVUChanged(t *testing.T) {
	fixture, server, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go server.StartPushPump(ctx)

	deadline := time.Now().Add(2 * time.Second)
	for fixture.ClientCount() < 1 && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if fixture.ClientCount() < 1 {
		t.Fatal("el pump no se suscribió al daemon")
	}

	wsURL := "ws" + strings.TrimPrefix(httpServer.URL, "http") + "/ws"
	conn, reader := dialWebSocket(t, wsURL)
	defer conn.Close()

	fixture.daemon.Push("vu_changed", map[string]any{"deck": 1, "vu": []any{0.3, 0.4}})
	conn.SetReadDeadline(time.Now().Add(2 * time.Second))
	payload := readFrame(t, reader)
	var event struct {
		Event string    `json:"event"`
		Deck  int       `json:"deck"`
		VU    []float64 `json:"vu"`
	}
	if err := json.Unmarshal(payload, &event); err != nil {
		t.Fatalf("push vu_changed no JSON: %s (%v)", payload, err)
	}
	if event.Event != "vu_changed" || event.Deck != 1 || len(event.VU) != 2 ||
		event.VU[0] != 0.3 || event.VU[1] != 0.4 {
		t.Fatalf("push vu_changed inesperado: %s", payload)
	}
}

func TestM5RoutesAreRegistered(t *testing.T) {
	fixture, server, _ := testServer(t)
	defer fixture.Close()
	handler := server.Handler()
	for _, tc := range []struct {
		method, target string
		status         int
	}{
		{http.MethodPost, "/analysis?path=/a.wav", http.StatusMethodNotAllowed},
		{http.MethodGet, "/analysis", http.StatusBadRequest},
		{http.MethodPost, "/vu?deck=1", http.StatusMethodNotAllowed},
		{http.MethodGet, "/vu?deck=3", http.StatusBadRequest},
		{http.MethodPost, "/library/search?q=Ada", http.StatusMethodNotAllowed},
		{http.MethodGet, "/library/search", http.StatusBadRequest},
	} {
		recorder := httptest.NewRecorder()
		handler.ServeHTTP(recorder, httptest.NewRequest(tc.method, tc.target, nil))
		if recorder.Code != tc.status {
			t.Fatalf("%s %s: esperaba %d, obtuve %d", tc.method, tc.target, tc.status, recorder.Code)
		}
	}
}
