package mcp

import (
	"context"
	"encoding/json"
	"net"
	"strings"
	"testing"
	"time"

	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/testutil"
)

// m4Case describes a new M4 tool, the daemon method it must forward to, and
// the arguments sent through JSON-RPC.
type m4Case struct {
	name    string
	method  string
	request string
	params  []string
}

func m4Cases() []m4Case {
	return []m4Case{
		{"juicy.db.import_folder", "db_import_folder",
			`{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"juicy.db.import_folder","arguments":{"path":"/music"}}}`,
			[]string{`"path":"/music"`}},
		{"juicy.db.query", "db_query",
			`{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"juicy.db.query","arguments":{"filters":{"artist":"Ada"}}}}`,
			[]string{`"filters"`, `"Ada"`}},
		{"juicy.db.playlist.create", "db_playlist_create",
			`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.db.playlist.create","arguments":{"name":"Chill","description":"slow"}}}`,
			[]string{`"name":"Chill"`, `"description":"slow"`}},
		{"juicy.db.playlist.add", "db_playlist_add",
			`{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.db.playlist.add","arguments":{"playlist":"Chill","track_path":"/music/a.mp3","position":2}}}`,
			[]string{`"playlist":"Chill"`, `"track_path":"/music/a.mp3"`, `"path":"/music/a.mp3"`, `"track":"/music/a.mp3"`, `"position":2`}},
		{"juicy.db.track.update", "db_track_update",
			`{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"juicy.db.track.update","arguments":{"path":"/music/a.mp3","changes":{"bpm":128,"rating":5}}}}`,
			[]string{`"path":"/music/a.mp3"`, `"bpm":128`, `"rating":5`}},
		{"juicy.db.folders", "db_list_folders",
			`{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"juicy.db.folders","arguments":{}}}`, nil},
		{"juicy.db.stats", "db_stats",
			`{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"juicy.db.stats","arguments":{}}}`, nil},
		{"juicy.stems.set", "stem_set",
			`{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"juicy.stems.set","arguments":{"deck":1,"stem":"vocals","gain":1.5,"on":true}}}`,
			[]string{`"deck":1`, `"stem":"vocals"`, `"gain":1.5`, `"on":true`, `"path":"/assets/audio/demo.wav"`}},
		{"juicy.stems.get", "stems_get",
			`{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"juicy.stems.get","arguments":{"deck":1}}}`,
			[]string{`"deck":1`, `"path":"/assets/audio/demo.wav"`}},
	}
}

func TestM4ToolsListed(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	list := response(t, server, `{"jsonrpc":"2.0","id":1,"method":"tools/list"}`)
	tools := list["result"].(map[string]any)["tools"].([]any)
	byName := make(map[string]Tool, len(tools))
	for _, raw := range tools {
		tool := raw.(map[string]any)
		schema, ok := tool["inputSchema"].(map[string]any)
		if !ok || schema["type"] != "object" || schema["properties"] == nil || tool["description"] == "" {
			t.Fatalf("tool M4 mal descrita: %v", tool)
		}
	}
	for _, tc := range m4Cases() {
		found := false
		for _, raw := range tools {
			if raw.(map[string]any)["name"] == tc.name {
				found = true
				break
			}
		}
		if !found {
			t.Fatalf("falta la tool %s", tc.name)
		}
	}
	for _, tool := range Tools() {
		byName[tool.Name] = tool
	}
	for _, tc := range m4Cases() {
		if got := byName[tc.name].Method(); got != tc.method {
			t.Fatalf("%s reenvía a %q, esperaba %q", tc.name, got, tc.method)
		}
	}
	if got := byName["juicy.project.save"].Method(); got != "" {
		t.Fatalf("juicy.project.save no debe inventar un método del daemon: %q", got)
	}
	if len(tools) != 42 {
		t.Fatalf("catálogo inesperado: %d tools (esperadas 42)", len(tools))
	}
}

func TestM4ToolsForwardToDaemon(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetResponse("db_stats", map[string]any{"tracks": 42})

	for _, tc := range m4Cases() {
		before := len(daemon.Calls())
		call := response(t, server, tc.request)
		result, ok := call["result"].(map[string]any)
		if !ok || result["isError"] != false {
			t.Fatalf("%s debería tener éxito: %v", tc.name, call)
		}
		text := result["content"].([]any)[0].(map[string]any)["text"].(string)
		if tc.name == "juicy.db.stats" && !strings.Contains(text, `"tracks":42`) {
			t.Fatalf("resultado del daemon no reenviado: %s", text)
		}
		calls := daemon.Calls()[before:]
		found := testutil.Call{}
		ok = false
		for _, c := range calls {
			if c.Method == tc.method {
				found = c
				ok = true
			}
		}
		if !ok {
			t.Fatalf("%s: no se reenvió %s: %+v", tc.name, tc.method, calls)
		}
		for _, fragment := range tc.params {
			if !strings.Contains(string(found.Params), fragment) {
				t.Fatalf("%s: parámetros no reenviados (%s): %s", tc.name, fragment, found.Params)
			}
		}
		if tc.name == "juicy.db.track.update" && strings.Contains(string(found.Params), `"changes"`) {
			t.Fatalf("changes debe aplanarse en el daemon: %s", found.Params)
		}
	}
}

func TestProjectSaveComposesExistingMethods(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetResponse("project_open", map[string]any{"name": "demo"})
	daemon.SetResponse("settings_set", map[string]any{"saved": true})

	call := response(t, server,
		`{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"juicy.project.save","arguments":{"path":"projects/demo.jsmx"}}}`)
	result := call["result"].(map[string]any)
	if result["isError"] != false {
		t.Fatalf("project.save debería tener éxito: %v", result)
	}
	text := result["content"].([]any)[0].(map[string]any)["text"].(string)
	var value map[string]any
	if err := json.Unmarshal([]byte(text), &value); err != nil {
		t.Fatalf("resultado no JSON: %s (%v)", text, err)
	}
	if value["last_project"] != "projects/demo.jsmx" {
		t.Fatalf("last_project no guardado: %v", value)
	}

	calls := daemon.Calls()
	if len(calls) != 2 {
		t.Fatalf("project.save debe componer dos métodos: %+v", calls)
	}
	if calls[0].Method != "project_open" || !strings.Contains(string(calls[0].Params), `"path":"projects/demo.jsmx"`) {
		t.Fatalf("project_open incorrecto: %+v", calls[0])
	}
	if calls[1].Method != "settings_set" ||
		!strings.Contains(string(calls[1].Params), `"key":"last_project"`) ||
		!strings.Contains(string(calls[1].Params), `"value":"projects/demo.jsmx"`) {
		t.Fatalf("settings_set incorrecto: %+v", calls[1])
	}
}

func TestProjectSavePropagatesDaemonError(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetError("project_open", "proyecto inválido")

	call := response(t, server,
		`{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"juicy.project.save","arguments":{"path":"bad.jsmx"}}}`)
	result := call["result"].(map[string]any)
	if result["isError"] != true {
		t.Fatalf("project.save debería fallar: %v", result)
	}
	text := result["content"].([]any)[0].(map[string]any)["text"].(string)
	if !strings.Contains(text, "project_open") || !strings.Contains(text, "proyecto inválido") {
		t.Fatalf("error no propagado: %s", text)
	}
	if calls := daemon.Calls(); len(calls) != 1 || calls[0].Method != "project_open" {
		t.Fatalf("no debe escribir last_project si project_open falló: %+v", calls)
	}
}

func TestM4ValidationRejectsBadArguments(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	for _, request := range []string{
		`{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"juicy.db.import_folder","arguments":{}}}`,
		`{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"juicy.db.import_folder","arguments":{"path":"  "}}}`,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.db.query","arguments":{}}}`,
		`{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.db.query","arguments":{"filters":"todo"}}}`,
		`{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"juicy.db.playlist.add","arguments":{"playlist":"Chill"}}}`,
		`{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"juicy.db.track.update","arguments":{"path":"/a.mp3","changes":[]}}}`,
		`{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"juicy.stems.set","arguments":{"deck":1,"stem":"vocals","gain":3,"on":true}}}`,
		`{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"juicy.stems.set","arguments":{"deck":1,"stem":"vocals","gain":1,"on":"yes"}}}`,
		`{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"juicy.stems.get","arguments":{"deck":3}}}`,
		`{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"juicy.project.save","arguments":{}}}`,
	} {
		result := response(t, server, request)["result"].(map[string]any)
		if result["isError"] != true {
			t.Fatalf("%s debería fallar: %v", request, result)
		}
	}
	if calls := daemon.Calls(); len(calls) != 0 {
		t.Fatalf("las llamadas inválidas no deben llegar al daemon: %+v", calls)
	}
}

func TestM4UnreachableDaemonAndDaemonErrorAreIsError(t *testing.T) {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	port := listener.Addr().(*net.TCPAddr).Port
	listener.Close()
	offline := New(bridge.New("127.0.0.1", port))

	for _, name := range []string{"juicy.db.stats", "juicy.stems.get", "juicy.project.save"} {
		args := `{}`
		if name == "juicy.stems.get" || name == "juicy.project.save" {
			args = `{"deck":1,"path":"p.jsmx"}`
		}
		request := `{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"` + name + `","arguments":` + args + `}}`
		call := response(t, offline, request)
		result := call["result"].(map[string]any)
		if result["isError"] != true || call["id"] != "x" {
			t.Fatalf("%s con daemon caído: %v", name, call)
		}
	}

	daemon := testutil.Start()
	defer daemon.Close()
	daemon.SetError("db_query", "consulta inválida")
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	call := response(t, server,
		`{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"juicy.db.query","arguments":{"filters":{}}}}`)
	result := call["result"].(map[string]any)
	if result["isError"] != true {
		t.Fatalf("error del daemon no propagado: %v", result)
	}
	text := result["content"].([]any)[0].(map[string]any)["text"].(string)
	if !strings.Contains(text, "consulta inválida") {
		t.Fatalf("mensaje de error inesperado: %s", text)
	}
}

func TestBridgeListenEventsAcceptsBothPushNames(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	client := bridge.New(daemon.Host(), daemon.Port())
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	received := make(chan string, 4)
	go func() {
		_ = client.ListenEvents(ctx, func(name string, raw json.RawMessage) {
			select {
			case received <- name + ":" + string(raw):
			default:
			}
		})
	}()

	deadline := time.Now().Add(2 * time.Second)
	for daemon.ClientCount() < 1 && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if daemon.ClientCount() < 1 {
		t.Fatal("la suscripción a eventos no se registró en el daemon")
	}
	daemon.Push("state_changed", map[string]any{"state": map[string]any{"product": "juicy-spicy"}})
	daemon.Push("db_changed", map[string]any{"db": map[string]any{"tracks": 7}})

	want := map[string]bool{}
	for len(want) < 2 {
		select {
		case event := <-received:
			switch {
			case strings.HasPrefix(event, "state_changed:"):
				want["state_changed"] = true
			case strings.HasPrefix(event, "db_changed:"):
				want["db_changed"] = true
			}
		case <-time.After(2 * time.Second):
			t.Fatalf("faltan pushes: %v", want)
		}
	}
}
