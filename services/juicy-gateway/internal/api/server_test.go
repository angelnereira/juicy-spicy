package api

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/config"
	"juicy-gateway/internal/testutil"
)

func testServer(t *testing.T) (*DaemonFixture, *Server, *httptest.Server) {
	t.Helper()
	daemon := testutil.Start()
	cfg := config.Default()
	client := bridge.New(daemon.Host(), daemon.Port())
	server := New(cfg, client)
	httpServer := httptest.NewServer(server.Handler())
	return &DaemonFixture{daemon}, server, httpServer
}

type DaemonFixture struct{ daemon *testutil.Daemon }

func (f *DaemonFixture) ClientCount() int { return f.daemon.ClientCount() }
func (f *DaemonFixture) Close()           { f.daemon.Close() }

func TestHealthStatusAndCommand(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()

	resp, err := http.Get(httpServer.URL + "/health")
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	var health map[string]any
	if err := json.NewDecoder(resp.Body).Decode(&health); err != nil {
		t.Fatal(err)
	}
	if resp.StatusCode != 200 || health["ok"] != true {
		t.Fatalf("health inesperado: %d %v", resp.StatusCode, health)
	}

	resp, err = http.Get(httpServer.URL + "/status")
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	var status map[string]any
	if err := json.NewDecoder(resp.Body).Decode(&status); err != nil {
		t.Fatal(err)
	}
	if resp.StatusCode != 200 || status["product"] != "juicy-spicy" {
		t.Fatalf("status inesperado: %d %v", resp.StatusCode, status)
	}

	body := `{"method":"set_bpm","params":{"deck":1,"bpm":132}}`
	resp, err = http.Post(httpServer.URL+"/command", "application/json", strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	var command map[string]any
	if err := json.NewDecoder(resp.Body).Decode(&command); err != nil {
		t.Fatal(err)
	}
	if resp.StatusCode != 200 || command["ok"] != true {
		t.Fatalf("command inesperado: %d %v", resp.StatusCode, command)
	}
}

func TestCommandErrors(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()

	for _, body := range []string{
		`not json`,
		`{"params":{}}`,
		`{"method":"fail","params":{}}`,
	} {
		resp, err := http.Post(httpServer.URL+"/command", "application/json", strings.NewReader(body))
		if err != nil {
			t.Fatal(err)
		}
		resp.Body.Close()
		if resp.StatusCode < 400 {
			t.Fatalf("%s debería fallar, devolvió %d", body, resp.StatusCode)
		}
	}
}

func TestCORSOnlyLocalhost(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()

	req, _ := http.NewRequest(http.MethodGet, httpServer.URL+"/health", nil)
	req.Header.Set("Origin", "http://localhost:3000")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	if got := resp.Header.Get("Access-Control-Allow-Origin"); got != "http://localhost:3000" {
		t.Fatalf("CORS local no reflejado: %q", got)
	}
	resp.Body.Close()

	req, _ = http.NewRequest(http.MethodGet, httpServer.URL+"/health", nil)
	req.Header.Set("Origin", "https://evil.example")
	resp, err = http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	if resp.StatusCode != http.StatusForbidden || resp.Header.Get("Access-Control-Allow-Origin") != "" {
		t.Fatalf("origen remoto no bloqueado: %d %q", resp.StatusCode, resp.Header.Get("Access-Control-Allow-Origin"))
	}
	resp.Body.Close()

	req, _ = http.NewRequest(http.MethodOptions, httpServer.URL+"/command", nil)
	req.Header.Set("Origin", "http://127.0.0.1:8080")
	resp, err = http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	if resp.StatusCode != http.StatusNoContent {
		t.Fatalf("preflight inesperado: %d", resp.StatusCode)
	}
	resp.Body.Close()
}

func TestWebSocketProxiesStateChanged(t *testing.T) {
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

	body := `{"method":"set_eq","params":{"deck":1,"band":"high","value":0.5}}`
	resp, err := http.Post(httpServer.URL+"/command", "application/json", strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()
	if resp.StatusCode != 200 {
		t.Fatalf("command falló: %d", resp.StatusCode)
	}

	conn.SetReadDeadline(time.Now().Add(2 * time.Second))
	payload := readFrame(t, reader)
	var event struct {
		Event string          `json:"event"`
		State json.RawMessage `json:"state"`
	}
	if err := json.Unmarshal(payload, &event); err != nil {
		t.Fatalf("push no JSON: %s (%v)", payload, err)
	}
	if event.Event != "state_changed" || !strings.Contains(string(event.State), "juicy-spicy") {
		t.Fatalf("push inesperado: %s", payload)
	}
}

func TestWebSocketRejectsRemoteOrigin(t *testing.T) {
	fixture, _, httpServer := testServer(t)
	defer fixture.Close()
	defer httpServer.Close()

	wsURL := "ws" + strings.TrimPrefix(httpServer.URL, "http") + "/ws"
	parsed, _ := url.Parse(wsURL)
	conn, err := net.Dial("tcp", parsed.Host)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	fmt.Fprintf(conn, "GET /ws HTTP/1.1\r\nHost: %s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"+
		"Sec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\nOrigin: https://evil.example\r\n\r\n",
		parsed.Host, base64.StdEncoding.EncodeToString([]byte("0123456789abcdef")))
	status, err := bufio.NewReader(conn).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(status, "403") {
		t.Fatalf("origen remoto no rechazado: %s", strings.TrimSpace(status))
	}
}

// --- Cliente WebSocket mínimo para las pruebas ---

func dialWebSocket(t *testing.T, wsURL string) (net.Conn, *bufio.Reader) {
	t.Helper()
	parsed, err := url.Parse(wsURL)
	if err != nil {
		t.Fatal(err)
	}
	conn, err := net.Dial("tcp", parsed.Host)
	if err != nil {
		t.Fatal(err)
	}
	key := base64.StdEncoding.EncodeToString([]byte("0123456789abcdef"))
	fmt.Fprintf(conn, "GET %s HTTP/1.1\r\nHost: %s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"+
		"Sec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\nOrigin: http://localhost:3000\r\n\r\n",
		parsed.Path, parsed.Host, key)
	reader := bufio.NewReader(conn)
	status, err := reader.ReadString('\n')
	if err != nil {
		conn.Close()
		t.Fatal(err)
	}
	if !strings.Contains(status, "101") {
		conn.Close()
		t.Fatalf("handshake falló: %s", strings.TrimSpace(status))
	}
	for {
		line, err := reader.ReadString('\n')
		if err != nil {
			conn.Close()
			t.Fatal(err)
		}
		if line == "\r\n" {
			break
		}
	}
	return conn, reader
}

func readFrame(t *testing.T, reader *bufio.Reader) []byte {
	t.Helper()
	var head [2]byte
	if _, err := io.ReadFull(reader, head[:]); err != nil {
		t.Fatal(err)
	}
	if head[0]&0x0f != 0x1 {
		t.Fatalf("opcode inesperado: %x", head[0])
	}
	length := int(head[1] & 0x7f)
	if length == 126 {
		var ext [2]byte
		if _, err := io.ReadFull(reader, ext[:]); err != nil {
			t.Fatal(err)
		}
		length = int(binary.BigEndian.Uint16(ext[:]))
	} else if length == 127 {
		var ext [8]byte
		if _, err := io.ReadFull(reader, ext[:]); err != nil {
			t.Fatal(err)
		}
		length = int(binary.BigEndian.Uint64(ext[:]))
	}
	payload := make([]byte, length)
	if _, err := io.ReadFull(reader, payload); err != nil {
		t.Fatal(err)
	}
	return payload
}
