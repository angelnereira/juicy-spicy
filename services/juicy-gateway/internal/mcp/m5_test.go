package mcp

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"

	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/testutil"
)

// m5Result devuelve el objeto de contenido de un tools/call y si fue error.
func m5Result(t *testing.T, server *Server, request string) (map[string]any, bool) {
	t.Helper()
	call := response(t, server, request)
	result, ok := call["result"].(map[string]any)
	if !ok {
		t.Fatalf("respuesta sin result: %v", call)
	}
	content := result["content"].([]any)[0].(map[string]any)
	var value map[string]any
	if err := json.Unmarshal([]byte(content["text"].(string)), &value); err != nil {
		// Los errores son texto plano, no JSON.
		return map[string]any{"error": content["text"]}, result["isError"] == true
	}
	return value, result["isError"] == true
}

func TestM5ToolsListed(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))

	list := response(t, server, `{"jsonrpc":"2.0","id":1,"method":"tools/list"}`)
	tools := list["result"].(map[string]any)["tools"].([]any)
	if len(tools) != 42 {
		t.Fatalf("catálogo inesperado: %d tools (esperadas 42)", len(tools))
	}
	methods := map[string]string{
		"juicy.analysis.key":   "get_analysis",
		"juicy.deck.vu":        "status",
		"juicy.db.import_mix":  "db_import_mix",
		"juicy.library.search": "db_query",
	}
	required := map[string][]string{
		"juicy.analysis.key":   {"path"},
		"juicy.deck.vu":        {"deck"},
		"juicy.db.import_mix":  {"path"},
		"juicy.library.search": {"query"},
	}
	found := map[string]bool{}
	for _, raw := range tools {
		tool := raw.(map[string]any)
		name, _ := tool["name"].(string)
		if _, ok := methods[name]; !ok {
			continue
		}
		found[name] = true
		schema, ok := tool["inputSchema"].(map[string]any)
		if !ok || tool["description"] == "" || schema["type"] != "object" {
			t.Fatalf("tool M5 mal descrita: %v", tool)
		}
		var got []string
		for _, item := range schema["required"].([]any) {
			got = append(got, item.(string))
		}
		if strings.Join(got, ",") != strings.Join(required[name], ",") {
			t.Fatalf("%s: required inesperado: %v", name, got)
		}
	}
	for name := range methods {
		if !found[name] {
			t.Fatalf("falta la tool %s", name)
		}
	}
	byName := make(map[string]Tool, len(Tools()))
	for _, tool := range Tools() {
		byName[tool.Name] = tool
	}
	for name, method := range methods {
		if got := byName[name].Method(); got != method {
			t.Fatalf("%s reenvía a %q, esperaba %q", name, got, method)
		}
	}
}

func TestAnalysisKeyProjectsDaemonResult(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	waveform := make([]any, 64)
	for i := range waveform {
		waveform[i] = float64(i) / 63
	}
	daemon.SetResponse("get_analysis", map[string]any{
		"path": "/music/a.wav", "key": "Am", "estimated_bpm": 128.5,
		"energy": 0.75, "waveform": waveform, "waveform_source": "analysis",
		"analysis": "ok", "extra": "no se expone",
	})

	value, isError := m5Result(t, server,
		`{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{"path":"/music/a.wav"}}}`)
	if isError {
		t.Fatalf("juicy.analysis.key falló: %v", value)
	}
	if len(value) != 5 || value["key"] != "Am" || value["estimated_bpm"] != 128.5 ||
		value["energy"] != 0.75 || value["waveform_source"] != "analysis" {
		t.Fatalf("proyección inesperada: %v", value)
	}
	got, ok := value["waveform"].([]any)
	if !ok || len(got) != len(waveform) {
		t.Fatalf("waveform inesperado: %v", value["waveform"])
	}
	for i := range waveform {
		if got[i] != waveform[i] {
			t.Fatalf("waveform[%d]=%v, esperaba %v", i, got[i], waveform[i])
		}
	}
	calls := daemon.Calls()
	if len(calls) != 1 || calls[0].Method != "get_analysis" ||
		!strings.Contains(string(calls[0].Params), `"path":"/music/a.wav"`) {
		t.Fatalf("get_analysis no recibió path: %+v", calls)
	}

	// Campos ausentes se normalizan a null, sin filtrar otros métodos.
	daemon.SetResponse("get_analysis", map[string]any{"estimated_bpm": 132, "energy": 0.5})
	value, isError = m5Result(t, server,
		`{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{"path":"/music/b.wav"}}}`)
	if isError || len(value) != 5 || value["key"] != nil || value["estimated_bpm"] != float64(132) ||
		value["waveform"] != nil || value["waveform_source"] != nil {
		t.Fatalf("proyección con campos ausentes inesperada: %v (error=%v)", value, isError)
	}

	// Pista no WAV: el daemon declara waveform:null y origen metadata; el
	// gateway lo reenvía sin reinterpretarlo.
	daemon.SetResponse("get_analysis", map[string]any{
		"key": "C", "estimated_bpm": 90, "energy": 0.2,
		"waveform": nil, "waveform_source": "metadata",
	})
	value, isError = m5Result(t, server,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{"path":"/music/c.mp3"}}}`)
	if isError || len(value) != 5 || value["waveform"] != nil || value["waveform_source"] != "metadata" {
		t.Fatalf("proyección no WAV inesperada: %v (error=%v)", value, isError)
	}
}

func TestImportMixForwardsToDaemon(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetResponse("db_import_mix", map[string]any{"tracks": 12})

	value, isError := m5Result(t, server,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.db.import_mix","arguments":{"path":"projects/demo.mix"}}}`)
	if isError || value["tracks"] != float64(12) {
		t.Fatalf("juicy.db.import_mix falló: %v (error=%v)", value, isError)
	}
	calls := daemon.Calls()
	if len(calls) != 1 || calls[0].Method != "db_import_mix" ||
		!strings.Contains(string(calls[0].Params), `"path":"projects/demo.mix"`) {
		t.Fatalf("db_import_mix no recibió path: %+v", calls)
	}
}

func TestDeckVUReadsStatusSnapshot(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetResponse("status", map[string]any{
		"product": "juicy-spicy",
		"decks": []any{
			map[string]any{"id": 1, "vu": []any{0.25, 0.5}},
			map[string]any{"id": 2, "vu": []any{0.75, 1}},
		},
	})

	for _, tc := range []struct {
		deck  int
		left  float64
		right float64
	}{
		{1, 0.25, 0.5},
		{2, 0.75, 1},
	} {
		request := fmt.Sprintf(`{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.deck.vu","arguments":{"deck":%d}}}`, tc.deck)
		value, isError := m5Result(t, server, request)
		if isError || value["deck"] != float64(tc.deck) {
			t.Fatalf("juicy.deck.vu deck %d falló: %v (error=%v)", tc.deck, value, isError)
		}
		vu, ok := value["vu"].([]any)
		if !ok || len(vu) != 2 || vu[0] != tc.left || vu[1] != tc.right {
			t.Fatalf("vu inesperado para deck %d: %v", tc.deck, value["vu"])
		}
	}
	for _, call := range daemon.Calls() {
		if call.Method != "status" {
			t.Fatalf("juicy.deck.vu debe leer status, encontró %s", call.Method)
		}
	}

	// Un snapshot con un único `vu` raíz también sirve para ambos decks.
	daemon.SetResponse("status", map[string]any{"vu": []any{0.5, 0.5}})
	value, isError := m5Result(t, server,
		`{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"juicy.deck.vu","arguments":{"deck":2}}}`)
	if isError || value["deck"] != float64(2) || len(value["vu"].([]any)) != 2 {
		t.Fatalf("vu raíz no reconocido: %v (error=%v)", value, isError)
	}
}

func TestLibrarySearchTool(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetResponse("db_query", map[string]any{
		"tracks": []any{
			map[string]any{"path": "/music/a.mp3", "title": "A"},
			map[string]any{"path": "/music/b.mp3", "title": "B"},
		},
		"count": 2,
	})

	value, isError := m5Result(t, server,
		`{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{"query":"Ada","folder_path":"/music","limit":5}}}`)
	if isError {
		t.Fatalf("juicy.library.search falló: %v", value)
	}
	if value["count"] != float64(2) || len(value["tracks"].([]any)) != 2 {
		t.Fatalf("resultado inesperado: %v", value)
	}
	calls := daemon.Calls()
	if len(calls) != 1 || calls[0].Method != "db_query" {
		t.Fatalf("no se reenvió db_query: %+v", calls)
	}
	for _, fragment := range []string{`"filters"`, `"search":"Ada"`, `"folder_path":"/music"`, `"limit":5`} {
		if !strings.Contains(string(calls[0].Params), fragment) {
			t.Fatalf("falta %s en los parámetros: %s", fragment, calls[0].Params)
		}
	}

	// Sin carpeta ni límite: el daemon recibe solo filters.search.
	before := len(daemon.Calls())
	daemon.SetResponse("db_query", []any{map[string]any{"path": "/music/c.mp3"}, map[string]any{"path": "/music/d.mp3"}})
	value, isError = m5Result(t, server,
		`{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{"query":"Chill"}}}`)
	if isError || value["count"] != float64(2) {
		t.Fatalf("lista plana no normalizada: %v (error=%v)", value, isError)
	}
	params := string(daemon.Calls()[before].Params)
	if !strings.Contains(params, `"search":"Chill"`) || strings.Contains(params, `"folder_path"`) || strings.Contains(params, `"limit"`) {
		t.Fatalf("parámetros opcionales inesperados: %s", params)
	}
}

func TestStemsSetSemanticNamesAndIntensity(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetResponse("stem_set", map[string]any{"ok": true})

	for _, stem := range []string{"voice", "bass", "instruments", "percussion"} {
		before := len(daemon.Calls())
		request := `{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.stems.set","arguments":{"deck":1,"stem":"` +
			stem + `","gain":1.2,"on":true,"intensity":0.6}}}`
		value, isError := m5Result(t, server, request)
		if isError || value["ok"] != true {
			t.Fatalf("stem %s falló: %v (error=%v)", stem, value, isError)
		}
		calls := daemon.Calls()[before:]
		found := false
		for _, call := range calls {
			if call.Method != "stem_set" {
				continue
			}
			found = true
			for _, fragment := range []string{`"stem":"` + stem + `"`, `"intensity":0.6`, `"deck":1`} {
				if !strings.Contains(string(call.Params), fragment) {
					t.Fatalf("stem %s: falta %s en %s", stem, fragment, call.Params)
				}
			}
		}
		if !found {
			t.Fatalf("stem %s no reenviado: %+v", stem, calls)
		}
	}
}

func TestM5ToolsPropagateErrors(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	server := New(bridge.New(daemon.Host(), daemon.Port()))
	daemon.SetError("get_analysis", "análisis roto")

	// El status del daemon falso no trae vu: debe devolver isError: true.
	value, isError := m5Result(t, server,
		`{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"juicy.deck.vu","arguments":{"deck":1}}}`)
	if !isError || !strings.Contains(value["error"].(string), "vu") {
		t.Fatalf("deck.vu sin vu debería fallar: %v", value)
	}

	value, isError = m5Result(t, server,
		`{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{"path":"/a.wav"}}}`)
	if !isError || !strings.Contains(value["error"].(string), "análisis roto") {
		t.Fatalf("error del daemon no propagado: %v", value)
	}

	before := len(daemon.Calls())
	for _, request := range []string{
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{}}}`,
		`{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{"path":"  "}}}`,
		`{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"juicy.db.import_mix","arguments":{}}}`,
		`{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"juicy.deck.vu","arguments":{"deck":3}}}`,
		`{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{}}}`,
		`{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{"query":"  "}}}`,
		`{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{"query":"Ada","folder_path":"  "}}}`,
		`{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{"query":"Ada","limit":0}}}`,
	} {
		result := response(t, server, request)["result"].(map[string]any)
		if result["isError"] != true {
			t.Fatalf("%s debería fallar: %v", request, result)
		}
	}
	if calls := daemon.Calls(); len(calls) != before {
		t.Fatalf("las llamadas inválidas no deben llegar al daemon: %+v", calls[before:])
	}
}
