package api

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"
)

// m4Request executes a request against the test HTTP server and returns its
// status, decoded body and raw body (for assertions on the daemon result).
func m4Request(t *testing.T, client *http.Client, method, target, body string, headers map[string]string) (int, map[string]any, string) {
	t.Helper()
	var reader io.Reader
	if body != "" {
		reader = strings.NewReader(body)
	}
	req, err := http.NewRequest(method, target, reader)
	if err != nil {
		t.Fatal(err)
	}
	for key, value := range headers {
		req.Header.Set(key, value)
	}
	resp, err := client.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	raw, err := io.ReadAll(resp.Body)
	if err != nil {
		t.Fatal(err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(raw, &decoded); err != nil {
		t.Fatalf("respuesta no JSON: %s (%v)", raw, err)
	}
	return resp.StatusCode, decoded, string(raw)
}

func TestDBAndStemsEndpoints(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetResponse("db_query", map[string]any{"tracks": []any{map[string]any{"path": "/music/a.mp3"}}})
	daemon.SetResponse("db_import_folder", map[string]any{"imported": 3})
	daemon.SetResponse("db_stats", map[string]any{"tracks": 42, "folders": 2})
	daemon.SetResponse("stems_get", map[string]any{"deck": 1, "stems": map[string]any{"vocals": true}})
	client := httpServer.Client()

	// Filtro como objeto JSON url-codificado.
	filter := url.QueryEscape(`{"artist":"Ada","bpm_min":120}`)
	status, _, raw := m4Request(t, client, http.MethodGet, httpServer.URL+"/db/tracks?filter="+filter, "", nil)
	if status != http.StatusOK || !strings.Contains(raw, "/music/a.mp3") {
		t.Fatalf("/db/tracks inesperado: %d %s", status, raw)
	}
	calls := daemon.Calls()
	last := calls[len(calls)-1]
	if last.Method != "db_query" || !strings.Contains(string(last.Params), `"filters"`) ||
		!strings.Contains(string(last.Params), `"artist":"Ada"`) {
		t.Fatalf("db_query no recibió los filtros: %+v", last)
	}

	// Filtro como texto libre.
	status, _, _ = m4Request(t, client, http.MethodGet, httpServer.URL+"/db/tracks?filter="+url.QueryEscape("Ada"), "", nil)
	if status != http.StatusOK {
		t.Fatalf("/db/tracks con texto falló: %d", status)
	}
	last = daemon.Calls()[len(daemon.Calls())-1]
	if last.Method != "db_query" || !strings.Contains(string(last.Params), `"search":"Ada"`) {
		t.Fatalf("filtro de texto no convertido: %+v", last)
	}

	// Sin filtro: objeto vacío.
	status, _, _ = m4Request(t, client, http.MethodGet, httpServer.URL+"/db/tracks", "", nil)
	if status != http.StatusOK {
		t.Fatalf("/db/tracks sin filtro falló: %d", status)
	}
	last = daemon.Calls()[len(daemon.Calls())-1]
	if !strings.Contains(string(last.Params), `"filters":{}`) {
		t.Fatalf("filtro vacío inesperado: %+v", last)
	}

	status, _, raw = m4Request(t, client, http.MethodPost, httpServer.URL+"/db/import",
		`{"path":"/music","recursive":true}`, map[string]string{"Content-Type": "application/json"})
	if status != http.StatusOK || !strings.Contains(raw, `"imported":3`) {
		t.Fatalf("/db/import inesperado: %d %s", status, raw)
	}
	last = daemon.Calls()[len(daemon.Calls())-1]
	if last.Method != "db_import_folder" || !strings.Contains(string(last.Params), `"path":"/music"`) ||
		!strings.Contains(string(last.Params), `"recursive":true`) {
		t.Fatalf("db_import_folder no recibió los parámetros: %+v", last)
	}

	status, _, raw = m4Request(t, client, http.MethodGet, httpServer.URL+"/db/stats", "", nil)
	if status != http.StatusOK || !strings.Contains(raw, `"tracks":42`) {
		t.Fatalf("/db/stats inesperado: %d %s", status, raw)
	}
	if last = daemon.Calls()[len(daemon.Calls())-1]; last.Method != "db_stats" {
		t.Fatalf("/db/stats no reenvió db_stats: %+v", last)
	}

	status, _, raw = m4Request(t, client, http.MethodGet, httpServer.URL+"/stems?deck=1", "", nil)
	if status != http.StatusOK || !strings.Contains(raw, `"vocals":true`) {
		t.Fatalf("/stems inesperado: %d %s", status, raw)
	}
	last = daemon.Calls()[len(daemon.Calls())-1]
	if last.Method != "stems_get" || !strings.Contains(string(last.Params), `"deck":1`) ||
		!strings.Contains(string(last.Params), `"path":"/assets/audio/demo.wav"`) {
		t.Fatalf("stems_get no recibió el deck ni la pista del deck: %+v", last)
	}
}

func TestDBAndStemsEndpointErrors(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetError("db_query", "consulta rota")
	client := httpServer.Client()

	for _, tc := range []struct {
		method, target, body string
		status               int
	}{
		{http.MethodPost, "/db/tracks", "", http.StatusMethodNotAllowed},
		{http.MethodGet, "/db/import", "", http.StatusMethodNotAllowed},
		{http.MethodPost, "/db/stats", "", http.StatusMethodNotAllowed},
		{http.MethodPost, "/stems", "", http.StatusMethodNotAllowed},
		{http.MethodGet, "/db/tracks?filter=" + strings.Repeat("x", 5000), "", http.StatusBadRequest},
		{http.MethodPost, "/db/import", `not json`, http.StatusBadRequest},
		{http.MethodPost, "/db/import", `{"limit":2}`, http.StatusBadRequest},
		{http.MethodGet, "/stems?deck=3", "", http.StatusBadRequest},
		{http.MethodGet, "/stems?deck=abc", "", http.StatusBadRequest},
		{http.MethodGet, "/db/tracks", "", http.StatusBadGateway}, // daemon devuelve ok:false
	} {
		status, decoded, _ := m4Request(t, client, tc.method, httpServer.URL+tc.target, tc.body, nil)
		if status != tc.status {
			t.Fatalf("%s %s: esperaba %d, obtuve %d (%v)", tc.method, tc.target, tc.status, status, decoded)
		}
	}
}

func TestDBEndpointDaemonUnreachable(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	fixture.Close()

	status, _, _ := m4Request(t, httpServer.Client(), http.MethodGet, httpServer.URL+"/db/stats", "", nil)
	if status != http.StatusBadGateway {
		t.Fatalf("/db/stats con daemon caído debería devolver 502, obtuve %d", status)
	}
}

func TestM4EndpointsOnlyLocalOrigins(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()
	daemon := fixture.daemon
	daemon.SetResponse("db_stats", map[string]any{"tracks": 1})

	status, _, _ := m4Request(t, httpServer.Client(), http.MethodGet, httpServer.URL+"/db/stats", "",
		map[string]string{"Origin": "http://localhost:3000"})
	if status != http.StatusOK {
		t.Fatalf("origen local bloqueado: %d", status)
	}
	req, _ := http.NewRequest(http.MethodGet, httpServer.URL+"/db/stats", nil)
	req.Header.Set("Origin", "https://evil.example")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusForbidden || resp.Header.Get("Access-Control-Allow-Origin") != "" {
		t.Fatalf("origen remoto permitido en /db/stats: %d %q", resp.StatusCode, resp.Header.Get("Access-Control-Allow-Origin"))
	}
}

func TestWebSocketForwardsDBChangedAndStateChanged(t *testing.T) {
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

	fixture.daemon.Push("db_changed", map[string]any{"db": map[string]any{"tracks": 9}})
	conn.SetReadDeadline(time.Now().Add(2 * time.Second))
	payload := readFrame(t, reader)
	var event struct {
		Event string          `json:"event"`
		DB    json.RawMessage `json:"db"`
	}
	if err := json.Unmarshal(payload, &event); err != nil {
		t.Fatalf("push db_changed no JSON: %s (%v)", payload, err)
	}
	if event.Event != "db_changed" || !strings.Contains(string(event.DB), `"tracks":9`) {
		t.Fatalf("push db_changed inesperado: %s", payload)
	}

	fixture.daemon.Push("state_changed", map[string]any{"state": map[string]any{"product": "juicy-spicy"}})
	conn.SetReadDeadline(time.Now().Add(2 * time.Second))
	payload = readFrame(t, reader)
	var stateEvent struct {
		Event string          `json:"event"`
		State json.RawMessage `json:"state"`
	}
	if err := json.Unmarshal(payload, &stateEvent); err != nil {
		t.Fatalf("push state_changed no JSON: %s (%v)", payload, err)
	}
	if stateEvent.Event != "state_changed" || !strings.Contains(string(stateEvent.State), "juicy-spicy") {
		t.Fatalf("push state_changed inesperado: %s", payload)
	}
}

// Asegura que las rutas nuevas están registradas en el mux y responden con su
// contrato, no con el 404 del ServeMux.
func TestNewRoutesAreRegistered(t *testing.T) {
	fixture, server, _ := testServer(t)
	defer fixture.Close()
	handler := server.Handler()
	for _, tc := range []struct {
		method, target string
		status         int
	}{
		{http.MethodGet, "/db/tracks?filter=" + strings.Repeat("x", 5000), http.StatusBadRequest},
		{http.MethodPost, "/db/import", http.StatusBadRequest},
		{http.MethodGet, "/db/stats", http.StatusOK},
		{http.MethodGet, "/stems?deck=3", http.StatusBadRequest},
		{http.MethodGet, "/ws", http.StatusBadRequest},
	} {
		recorder := httptest.NewRecorder()
		handler.ServeHTTP(recorder, httptest.NewRequest(tc.method, tc.target, nil))
		if recorder.Code != tc.status {
			t.Fatalf("%s %s: esperaba %d, obtuve %d", tc.method, tc.target, tc.status, recorder.Code)
		}
	}
}
