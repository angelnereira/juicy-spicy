// Package mcp implementa el servidor MCP por stdio sobre JSON-RPC 2.0.
//
// Soporta initialize, tools/list y tools/call. Todas las herramientas se
// reenvían al daemon Rust por TCP con el mismo contrato que el MCP de Rust;
// si el daemon no responde, tools/call devuelve isError: true.
package mcp

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"

	"juicy-gateway/internal/bridge"
)

const (
	// ProtocolVersion es la versión de MCP que anuncia el servidor.
	ProtocolVersion = "2024-11-05"
	serverName      = "juicy-spicy"
	serverVersion   = "0.1.0"
)

// Tool describe una herramienta MCP y el método del daemon al que se traduce.
type Tool struct {
	Name        string         `json:"name"`
	Description string         `json:"description"`
	InputSchema map[string]any `json:"inputSchema"`

	method string
}

// Method devuelve el método del daemon al que reenvía la herramienta.
func (t Tool) Method() string { return t.method }

// Tools devuelve el catálogo completo. Los nombres juicy.* son los mismos
// que expone el MCP de Rust, ampliados con hotcue/loop/effect/analysis/record.
func Tools() []Tool {
	deck := map[string]any{"type": "integer", "minimum": 1, "maximum": 2, "description": "Deck 1 o 2"}
	bpm := map[string]any{"type": "number", "minimum": 60, "maximum": 200}
	path := map[string]any{"type": "string", "description": "Ruta local del archivo o carpeta"}
	unit := map[string]any{"type": "number", "minimum": 0, "maximum": 1}
	slot := map[string]any{"type": "integer", "minimum": 1, "description": "Número de slot/punto (según el daemon)"}
	value := map[string]any{"description": "Valor dependiente del método"}

	return []Tool{
		{
			Name: "juicy.status", method: "status",
			Description: "Estado del producto (decks, BPM, reproducción y audio) vía juicy-bridge",
			InputSchema: object(nil),
		},
		{
			Name: "juicy.deck.play", method: "play",
			Description: "Reproduce el deck indicado (1-2)",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.deck.pause", method: "pause",
			Description: "Pausa el deck indicado (1-2)",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.deck.load_track", method: "load_track",
			Description: "Carga un archivo de audio local en el deck indicado (1-2)",
			InputSchema: object(map[string]any{"deck": deck, "path": path}, "deck", "path"),
		},
		{
			Name: "juicy.deck.set_bpm", method: "set_bpm",
			Description: "Ajusta el BPM de un deck (1-2, rango 60-200)",
			InputSchema: object(map[string]any{"deck": deck, "bpm": bpm}, "deck", "bpm"),
		},
		{
			Name: "juicy.deck.set_gain", method: "set_gain",
			Description: "Ajusta la ganancia normalizada de un deck (0..=1)",
			InputSchema: object(map[string]any{"deck": deck, "value": unit}, "deck", "value"),
		},
		{
			Name: "juicy.deck.set_volume", method: "set_volume",
			Description: "Alias de set_gain usado por la UI (0..=1)",
			InputSchema: object(map[string]any{"deck": deck, "volume": unit}, "deck", "volume"),
		},
		{
			Name: "juicy.deck.set_eq", method: "set_eq",
			Description: "Ajusta una banda EQ (low|mid|high) de un deck",
			InputSchema: object(map[string]any{
				"deck": deck, "band": map[string]any{"type": "string", "enum": []string{"low", "mid", "high"}}, "value": unit,
			}, "deck", "band", "value"),
		},
		{
			Name: "juicy.deck.cue", method: "cue",
			Description: "Lleva el cursor del deck al punto de cue",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.deck.sync", method: "sync",
			Description: "Sincroniza un deck con el otro",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.mixer.set_crossfader", method: "set_crossfader",
			Description: "Ajusta el crossfader (0..=1)",
			InputSchema: object(map[string]any{"value": unit}, "value"),
		},
		{
			Name: "juicy.hotcue", method: "hotcue",
			Description: "Dispara o asigna un hotcue del deck (parámetros según el daemon)",
			InputSchema: object(map[string]any{"deck": deck, "slot": slot, "index": slot, "action": map[string]any{"type": "string"}, "at": map[string]any{"type": "number"}}, "deck"),
		},
		{
			Name: "juicy.hotcue.clear", method: "hotcue_clear",
			Description: "Borra un hotcue del deck",
			InputSchema: object(map[string]any{"deck": deck, "slot": slot, "index": slot}, "deck"),
		},
		{
			Name: "juicy.loop", method: "loop",
			Description: "Activa un bucle en el deck (parámetros según el daemon)",
			InputSchema: object(map[string]any{"deck": deck, "start": map[string]any{"type": "number"}, "end": map[string]any{"type": "number"}, "beats": map[string]any{"type": "number"}, "size": map[string]any{"type": "number"}}, "deck"),
		},
		{
			Name: "juicy.loop.exit", method: "loop_exit",
			Description: "Sale del bucle activo del deck",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.loop.reloop", method: "reloop",
			Description: "Reactiva el último bucle del deck",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.effect", method: "set_effect",
			Description: "Aplica un efecto al deck (parámetros según el daemon)",
			InputSchema: object(map[string]any{"deck": deck, "effect": map[string]any{"type": "string"}, "name": map[string]any{"type": "string"}, "value": value, "amount": unit}, "deck"),
		},
		{
			Name: "juicy.effect.clear", method: "clear_effect",
			Description: "Limpia los efectos del deck",
			InputSchema: object(map[string]any{"deck": deck}, "deck"),
		},
		{
			Name: "juicy.record.start", method: "record_start",
			Description: "Empieza a grabar la sesión",
			InputSchema: object(nil),
		},
		{
			Name: "juicy.record.stop", method: "record_stop",
			Description: "Detiene la grabación de la sesión",
			InputSchema: object(nil),
		},
		{
			Name: "juicy.analysis.get", method: "get_analysis",
			Description: "Devuelve el análisis (BPM/energía) disponible para una pista",
			InputSchema: object(map[string]any{"path": path, "deck": deck}),
		},
		{
			Name: "juicy.library.scan", method: "library_scan",
			Description: "Escanea una carpeta local y devuelve pistas con metadatos y BPM",
			InputSchema: object(map[string]any{"path": path, "limit": map[string]any{"type": "integer", "minimum": 1}}, "path"),
		},
		{
			Name: "juicy.library.load", method: "library_load",
			Description: "Alias de load_track para cargar una pista de la biblioteca",
			InputSchema: object(map[string]any{"deck": deck, "path": path}, "deck", "path"),
		},
		{
			Name: "juicy.project.open", method: "project_open",
			Description: "Abre un proyecto .jsmx y sus playlists .mix",
			InputSchema: object(map[string]any{"path": path}, "path"),
		},
		{
			Name: "juicy.youtube.import", method: "youtube_import",
			Description: "Importa metadatos de una playlist de YouTube Music (sin audio)",
			InputSchema: object(map[string]any{"url": map[string]any{"type": "string"}}, "url"),
		},
		{
			Name: "juicy.settings.get", method: "settings_get",
			Description: "Lee la configuración persistente del daemon",
			InputSchema: object(nil),
		},
		{
			Name: "juicy.settings.set", method: "settings_set",
			Description: "Escribe la configuración persistente del daemon",
			InputSchema: object(map[string]any{"key": map[string]any{"type": "string"}, "value": value}, "key", "value"),
		},
		{
			// Igual que en el MCP de Rust: se resuelve en local, sin daemon.
			Name:        "juicy.ai.complete",
			Description: "Completa un prompt localmente con el proveedor mock (sin daemon ni secretos)",
			InputSchema: object(map[string]any{"prompt": map[string]any{"type": "string"}}, "prompt"),
		},
	}
}

func object(properties map[string]any, required ...string) map[string]any {
	if properties == nil {
		properties = map[string]any{}
	}
	schema := map[string]any{"type": "object", "properties": properties}
	if len(required) > 0 {
		schema["required"] = required
	}
	return schema
}

// Server despacha las peticiones JSON-RPC al daemon.
type Server struct {
	bridge *bridge.Client
	tools  []Tool
}

// New crea un servidor MCP contra el cliente del daemon dado.
func New(client *bridge.Client) *Server {
	return &Server{bridge: client, tools: Tools()}
}

// CallTool valida los argumentos mínimos y reenvía la llamada al daemon.
func (s *Server) CallTool(ctx context.Context, name string, args map[string]any) (json.RawMessage, error) {
	var tool *Tool
	for i := range s.tools {
		if s.tools[i].Name == name {
			tool = &s.tools[i]
			break
		}
	}
	if tool == nil {
		return nil, fmt.Errorf("tool desconocida: %s", name)
	}
	if err := validate(tool, args); err != nil {
		return nil, err
	}
	if args == nil {
		args = map[string]any{}
	}
	// Las herramientas sin método se resuelven en local (juicy.ai.complete),
	// igual que en el MCP de Rust.
	if tool.method == "" {
		prompt, _ := args["prompt"].(string)
		prompt = strings.TrimSpace(prompt)
		if prompt == "" {
			return nil, fmt.Errorf("prompt requerido")
		}
		encoded, err := json.Marshal(map[string]any{
			"text":     "juicy-spicy sugiere: " + prompt,
			"provider": "mock",
		})
		return encoded, err
	}
	return s.bridge.Call(ctx, tool.method, args)
}

func validate(tool *Tool, args map[string]any) error {
	for _, field := range stringSlice(tool.InputSchema["required"]) {
		if _, ok := args[field]; !ok {
			return fmt.Errorf("%s requerido", field)
		}
	}
	if raw, ok := args["deck"]; ok {
		deck, ok := asInt(raw)
		if !ok || deck < 1 || deck > 2 {
			return fmt.Errorf("deck fuera de rango (1-2)")
		}
	}
	if raw, ok := args["bpm"]; ok {
		bpm, ok := asFloat(raw)
		if !ok || bpm < 60 || bpm > 200 {
			return fmt.Errorf("bpm debe estar entre 60 y 200")
		}
	}
	for _, field := range []string{"path", "url"} {
		if raw, ok := args[field]; ok {
			text, isString := raw.(string)
			if !isString || strings.TrimSpace(text) == "" {
				return fmt.Errorf("%s no puede estar vacío", field)
			}
		}
	}
	return nil
}

func stringSlice(value any) []string {
	items, ok := value.([]string)
	if ok {
		return items
	}
	raw, ok := value.([]any)
	if !ok {
		return nil
	}
	out := make([]string, 0, len(raw))
	for _, item := range raw {
		if text, ok := item.(string); ok {
			out = append(out, text)
		}
	}
	return out
}

func asInt(value any) (int, bool) {
	switch v := value.(type) {
	case float64:
		return int(v), v == float64(int(v))
	case json.Number:
		i, err := v.Int64()
		return int(i), err == nil
	case int:
		return v, true
	default:
		return 0, false
	}
}

func asFloat(value any) (float64, bool) {
	switch v := value.(type) {
	case float64:
		return v, true
	case json.Number:
		f, err := v.Float64()
		return f, err == nil
	case int:
		return float64(v), true
	default:
		return 0, false
	}
}

// Request es una petición JSON-RPC 2.0 recibida por stdio.
type Request struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      any             `json:"id"`
	Method  string          `json:"method"`
	Params  json.RawMessage `json:"params"`
}

// Handle procesa una línea y devuelve la respuesta ya serializada. Devuelve
// nil para notificaciones, que no deben respuesta.
func (s *Server) Handle(ctx context.Context, line []byte) []byte {
	var request Request
	if err := json.Unmarshal(line, &request); err != nil {
		return rpcError(nil, -32700, fmt.Sprintf("parse error: %v", err))
	}
	if strings.HasPrefix(request.Method, "notifications/") {
		return nil
	}
	if request.Method == "" {
		return rpcError(request.ID, -32600, "invalid request")
	}

	switch request.Method {
	case "initialize":
		return rpcResult(request.ID, map[string]any{
			"protocolVersion": ProtocolVersion,
			"capabilities":    map[string]any{"tools": map[string]any{}},
			"serverInfo":      map[string]any{"name": serverName, "version": serverVersion},
		})
	case "tools/list":
		return rpcResult(request.ID, map[string]any{"tools": s.tools})
	case "tools/call":
		return s.handleToolCall(ctx, request)
	default:
		return rpcError(request.ID, -32601, "method not found")
	}
}

func (s *Server) handleToolCall(ctx context.Context, request Request) []byte {
	var params struct {
		Name      string         `json:"name"`
		Arguments map[string]any `json:"arguments"`
	}
	if len(request.Params) > 0 && string(request.Params) != "null" {
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return toolError(request.ID, fmt.Sprintf("params inválidos: %v", err))
		}
	}
	result, err := s.CallTool(ctx, params.Name, params.Arguments)
	if err != nil {
		return toolError(request.ID, err.Error())
	}
	return toolResult(request.ID, result, false)
}

func rpcResult(id any, result any) []byte {
	return encode(map[string]any{"jsonrpc": "2.0", "id": id, "result": result})
}

func rpcError(id any, code int, message string) []byte {
	return encode(map[string]any{
		"jsonrpc": "2.0",
		"id":      id,
		"error":   map[string]any{"code": code, "message": message},
	})
}

func toolResult(id any, result json.RawMessage, isError bool) []byte {
	if len(result) == 0 {
		result = json.RawMessage("null")
	}
	return rpcResult(id, map[string]any{
		"content": []any{map[string]any{"type": "text", "text": string(result)}},
		"isError": isError,
	})
}

func toolError(id any, message string) []byte {
	return rpcResult(id, map[string]any{
		"content": []any{map[string]any{"type": "text", "text": message}},
		"isError": true,
	})
}

func encode(value any) []byte {
	encoded, err := json.Marshal(value)
	if err != nil {
		return []byte(`{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"internal error"}}`)
	}
	return encoded
}
