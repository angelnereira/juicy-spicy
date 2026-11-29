package mcp

import (
	"context"
	"encoding/json"
	"net"
	"strings"
	"testing"

	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/testutil"
)

func decode(t *testing.T, raw []byte) map[string]any {
	t.Helper()
	var value map[string]any
	if err := json.Unmarshal(raw, &value); err != nil {
		t.Fatalf("respuesta no JSON: %s (%v)", raw, err)
	}
	return value
}

func response(t *testing.T, s *Server, request string) map[string]any {
	t.Helper()
	return decode(t, s.Handle(context.Background(), []byte(request)))
}

func TestInitializeAndToolsList(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	init := response(t, server, `{"jsonrpc":"2.0","id":1,"method":"initialize"}`)
	result, ok := init["result"].(map[string]any)
	if !ok || result["protocolVersion"] != ProtocolVersion {
		t.Fatalf("initialize inesperado: %v", init)
	}
	capabilities, ok := result["capabilities"].(map[string]any)
	if !ok || capabilities["tools"] == nil {
		t.Fatalf("capabilities sin tools: %v", result)
	}

	list := response(t, server, `{"jsonrpc":"2.0","id":2,"method":"tools/list"}`)
	tools := list["result"].(map[string]any)["tools"].([]any)
	names := make(map[string]bool, len(tools))
	for _, raw := range tools {
		tool := raw.(map[string]any)
		name, _ := tool["name"].(string)
		names[name] = true
		if tool["description"] == "" || tool["inputSchema"].(map[string]any)["type"] != "object" {
			t.Fatalf("tool mal descrita: %v", tool)
		}
	}
	for _, required := range []string{
		"juicy.status", "juicy.deck.play", "juicy.deck.set_bpm", "juicy.hotcue",
		"juicy.loop", "juicy.effect", "juicy.library.scan", "juicy.project.open",
		"juicy.ai.complete", "juicy.deck.load_track", "juicy.youtube.import",
	} {
		if !names[required] {
			t.Fatalf("falta la tool %s", required)
		}
	}
}

func TestToolCallForwardsToDaemon(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	call := response(t, server,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.hotcue","arguments":{"deck":1,"slot":3}}}`)
	result := call["result"].(map[string]any)
	if result["isError"] != false {
		t.Fatalf("la llamada debería tener éxito: %v", result)
	}
	content := result["content"].([]any)[0].(map[string]any)
	if content["type"] != "text" || !strings.Contains(content["text"].(string), `"hotcue"`) {
		t.Fatalf("contenido inesperado: %v", content)
	}
	calls := daemon.Calls()
	if len(calls) != 1 || calls[0].Method != "hotcue" ||
		!strings.Contains(string(calls[0].Params), `"slot":3`) {
		t.Fatalf("no se reenvió la llamada: %+v", calls)
	}
}

func TestUnreachableDaemonReturnsIsError(t *testing.T) {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	port := listener.Addr().(*net.TCPAddr).Port
	listener.Close()
	server := New(bridge.New("127.0.0.1", port))

	call := response(t, server,
		`{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"juicy.status","arguments":{}}}`)
	if call["id"] != "x" {
		t.Fatalf("id no conservado: %v", call)
	}
	result := call["result"].(map[string]any)
	if result["isError"] != true {
		t.Fatalf("debería ser error: %v", result)
	}
	text := result["content"].([]any)[0].(map[string]any)["text"].(string)
	if !strings.Contains(text, "daemon juicy-bridge no responde") {
		t.Fatalf("mensaje inesperado: %s", text)
	}
}

func TestAiCompleteIsLocal(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	result := response(t, server,
		`{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"juicy.ai.complete","arguments":{"prompt":"mezcla el deck 1"}}}`)
	content := result["result"].(map[string]any)["content"].([]any)[0].(map[string]any)
	if !strings.Contains(content["text"].(string), "deck 1") ||
		!strings.Contains(content["text"].(string), "mock") {
		t.Fatalf("respuesta local inesperada: %v", content)
	}
	if len(daemon.Calls()) != 0 {
		t.Fatalf("juicy.ai.complete no debe consultar al daemon: %+v", daemon.Calls())
	}
}

func TestValidationUnknownToolAndNotifications(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	for _, request := range []string{
		`{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"juicy.deck.set_bpm","arguments":{"deck":1,"bpm":300}}}`,
		`{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"juicy.project.open","arguments":{}}}`,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.nope","arguments":{}}}`,
	} {
		result := response(t, server, request)["result"].(map[string]any)
		if result["isError"] != true {
			t.Fatalf("%s debería fallar: %v", request, result)
		}
	}
	if len(daemon.Calls()) != 0 {
		t.Fatalf("las llamadas inválidas no deben llegar al daemon: %+v", daemon.Calls())
	}

	if raw := server.Handle(context.Background(), []byte(`{"jsonrpc":"2.0","method":"notifications/initialized"}`)); raw != nil {
		t.Fatalf("las notificaciones no llevan respuesta: %s", raw)
	}
	parseError := response(t, server, `{no es json`)
	if parseError["error"].(map[string]any)["code"] != float64(-32700) {
		t.Fatalf("parse error inesperado: %v", parseError)
	}
	unknown := response(t, server, `{"jsonrpc":"2.0","id":9,"method":"nope"}`)
	if unknown["error"].(map[string]any)["code"] != float64(-32601) {
		t.Fatalf("method not found inesperado: %v", unknown)
	}
}
