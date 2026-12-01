// Package api expone el daemon Rust como HTTP local y WebSocket.
//
// Endpoints:
//
//	GET  /health          estado del proceso (no consulta al daemon)
//	GET  /status          snapshot del daemon
//	POST /command         {"method":"...","params":{...}} reenviado al daemon
//	GET  /db/tracks       consulta de pistas (?filter=objeto JSON o texto)
//	GET  /library/search  búsqueda (?q=texto&folder=ruta) como {tracks,count}
//	POST /db/import       {"path":"..."} importa una carpeta a la BD
//	GET  /db/stats        estadísticas de la BD
//	GET  /stems           estado de stems (?deck=1|2)
//	GET  /analysis        {key,estimated_bpm,energy,waveform,waveform_source} (?path=...)
//	GET  /vu              VU del deck (?deck=1|2)
//	GET  /ws              proxy de state_changed, db_changed y vu_changed
//
// CORS se permite solo a orígenes localhost. Nunca se registran parámetros,
// tokens ni secretos en los logs.
package api

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"

	"juicy-gateway/internal/bridge"
	"juicy-gateway/internal/config"
	"juicy-gateway/internal/ws"
)

const pushRetry = time.Second

// Server agrupa el handler HTTP, el hub WebSocket y el cliente del daemon.
type Server struct {
	cfg    config.Config
	bridge *bridge.Client
	hub    *hub
}

// New crea el servidor API para la configuración dada.
func New(cfg config.Config, client *bridge.Client) *Server {
	return &Server{cfg: cfg, bridge: client, hub: newHub()}
}

// Handler devuelve el http.Handler con CORS restringido a localhost.
func (s *Server) Handler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/health", s.health)
	mux.HandleFunc("/status", s.status)
	mux.HandleFunc("/command", s.command)
	mux.HandleFunc("/db/tracks", s.dbTracks)
	mux.HandleFunc("/library/search", s.librarySearch)
	mux.HandleFunc("/db/import", s.dbImport)
	mux.HandleFunc("/db/stats", s.dbStats)
	mux.HandleFunc("/stems", s.stems)
	mux.HandleFunc("/analysis", s.analysis)
	mux.HandleFunc("/vu", s.vu)
	mux.HandleFunc("/ws", s.websocket)
	return localOnlyCORS(mux)
}

// StartPushPump mantiene una conexión de suscripción al daemon y reparte cada
// push a los clientes WebSocket conectados. Acepta `state_changed`,
// `db_changed` y `vu_changed`; el objeto del daemon se reenvía tal cual, sin
// registrarlo.
// Se reconecta ante cortes.
func (s *Server) StartPushPump(ctx context.Context) {
	for ctx.Err() == nil {
		err := s.bridge.ListenEvents(ctx, func(name string, raw json.RawMessage) {
			if name != "state_changed" && name != "db_changed" && name != "vu_changed" {
				return
			}
			s.hub.broadcast(bytes.TrimRight(raw, "\r\n"))
		})
		if ctx.Err() != nil {
			return
		}
		log.Printf("juicy-api: push del daemon no disponible; reintentando en %s: %v", pushRetry, err)
		timer := time.NewTimer(pushRetry)
		select {
		case <-ctx.Done():
			timer.Stop()
			return
		case <-timer.C:
		}
	}
}

// ListenAndServe atiende HTTP en 127.0.0.1:<api-port> y cierra al cancelar ctx.
func (s *Server) ListenAndServe(ctx context.Context, addr string) error {
	httpServer := &http.Server{
		Addr:              addr,
		Handler:           s.Handler(),
		ReadHeaderTimeout: 5 * time.Second,
		ReadTimeout:       15 * time.Second,
		WriteTimeout:      30 * time.Second,
		IdleTimeout:       60 * time.Second,
	}
	done := make(chan struct{})
	go func() {
		select {
		case <-ctx.Done():
			shutdownCtx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
			defer cancel()
			_ = httpServer.Shutdown(shutdownCtx)
		case <-done:
		}
	}()
	defer close(done)
	err := httpServer.ListenAndServe()
	if err == http.ErrServerClosed && ctx.Err() != nil {
		return nil
	}
	return err
}

func (s *Server) health(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"ok":      true,
		"service": "juicy-api",
		"bridge":  s.bridge.Addr(),
	})
}

func (s *Server) status(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	result, err := s.bridge.Call(r.Context(), "status", nil)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

func (s *Server) command(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		methodNotAllowed(w, "POST")
		return
	}
	var request struct {
		Method string          `json:"method"`
		Params json.RawMessage `json:"params"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&request); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "JSON inválido"})
		return
	}
	request.Method = strings.TrimSpace(request.Method)
	if request.Method == "" {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "method requerido"})
		return
	}
	if len(request.Params) == 0 || string(request.Params) == "null" {
		request.Params = json.RawMessage("{}")
	}
	if !json.Valid(request.Params) {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "params inválidos"})
		return
	}

	result, err := s.bridge.Call(r.Context(), request.Method, request.Params)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"ok": true, "result": result})
}

// maxFilterLen limita el tamaño del parámetro `filter` para no regalarle al
// daemon (ni a los logs) un cuerpo desproporcionado.
const maxFilterLen = 4096

// dbTracks reenvía GET /db/tracks?filter=... como db_query al daemon. El filtro
// puede ser un objeto JSON url-codificado o texto libre (se convierte en
// {"search": "..."}).
func (s *Server) dbTracks(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	filter := strings.TrimSpace(r.URL.Query().Get("filter"))
	if len(filter) > maxFilterLen {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "filter demasiado largo"})
		return
	}
	filters := map[string]any{}
	if filter != "" {
		var decoded any
		if err := json.Unmarshal([]byte(filter), &decoded); err == nil {
			if object, ok := decoded.(map[string]any); ok {
				filters = object
			} else {
				filters = map[string]any{"search": fmt.Sprint(decoded)}
			}
		} else {
			filters = map[string]any{"search": filter}
		}
	}
	result, err := s.bridge.Call(r.Context(), "db_query", map[string]any{"filters": filters})
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

// librarySearch reenvía GET /library/search?q=...&folder=... como db_query
// con filters {search, folder_path} y devuelve {tracks, count}, igual que la
// tool juicy.library.search. Sin parámetro limit: usa el del daemon.
func (s *Server) librarySearch(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	query := strings.TrimSpace(r.URL.Query().Get("q"))
	if query == "" || len(query) > maxFilterLen {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "q requerido o demasiado largo"})
		return
	}
	folder := strings.TrimSpace(r.URL.Query().Get("folder"))
	if len(folder) > maxPathLen {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "folder demasiado largo"})
		return
	}
	result, err := s.bridge.SearchLibrary(r.Context(), query, folder, 0)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

// dbImport reenvía POST /db/import como db_import_folder al daemon. Solo se
// acepta un objeto JSON pequeño; se valida `path` pero nunca se imprime.
func (s *Server) dbImport(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		methodNotAllowed(w, "POST")
		return
	}
	var request map[string]any
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&request); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "JSON inválido"})
		return
	}
	rawPath, ok := request["path"].(string)
	if !ok || strings.TrimSpace(rawPath) == "" {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "path requerido"})
		return
	}
	result, err := s.bridge.Call(r.Context(), "db_import_folder", request)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"ok": true, "result": result})
}

// dbStats reenvía GET /db/stats como db_stats al daemon.
func (s *Server) dbStats(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	result, err := s.bridge.Call(r.Context(), "db_stats", nil)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

// stems reenvía GET /stems?deck=1|2 como stems_get al daemon.
func (s *Server) stems(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	deck, err := strconv.Atoi(strings.TrimSpace(r.URL.Query().Get("deck")))
	if err != nil || deck < 1 || deck > 2 {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "deck debe ser 1 o 2"})
		return
	}
	params := map[string]any{"deck": deck}
	// El daemon identifica los stems por pista; si el deck tiene una cargada,
	// se añade su ruta como alias sin perder el parámetro público `deck`.
	if trackPath := s.bridge.DeckTrackPath(r.Context(), deck); trackPath != "" {
		params["path"] = trackPath
	}
	result, err := s.bridge.Call(r.Context(), "stems_get", params)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

// maxPathLen limita el parámetro `path` de /analysis igual que maxFilterLen
// limita `filter`: la ruta nunca se imprime en los logs.
const maxPathLen = 4096

// analysis reenvía GET /analysis?path=... como get_analysis y devuelve solo
// {key, estimated_bpm, energy, waveform, waveform_source}, igual que la tool
// juicy.analysis.key.
func (s *Server) analysis(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	path := strings.TrimSpace(r.URL.Query().Get("path"))
	if path == "" || len(path) > maxPathLen {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "path requerido o demasiado largo"})
		return
	}
	result, err := s.bridge.AnalysisKey(r.Context(), path)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

// vu reenvía GET /vu?deck=1|2 como una lectura de status y devuelve
// {deck, vu:[f32;2]}, igual que la tool juicy.deck.vu.
func (s *Server) vu(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	deck, err := strconv.Atoi(strings.TrimSpace(r.URL.Query().Get("deck")))
	if err != nil || deck < 1 || deck > 2 {
		writeJSON(w, http.StatusBadRequest, map[string]any{"ok": false, "error": "deck debe ser 1 o 2"})
		return
	}
	result, err := s.bridge.DeckVU(r.Context(), deck)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]any{"ok": false, "error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, result)
}

func (s *Server) websocket(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		methodNotAllowed(w, "GET")
		return
	}
	conn, err := ws.Upgrade(w, r)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	client := s.hub.add(conn)
	conn.ReadLoop(func() { s.hub.remove(client) })
}

// localOnlyCORS solo refleja orígenes locales; al resto ni siquiera se les
// devuelve la cabecera, por lo que el navegador bloquea la respuesta.
func localOnlyCORS(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		origin := r.Header.Get("Origin")
		if origin != "" {
			if !isLocalOrigin(origin) {
				http.Error(w, "origin not allowed", http.StatusForbidden)
				return
			}
			w.Header().Set("Access-Control-Allow-Origin", origin)
			w.Header().Set("Vary", "Origin")
			w.Header().Set("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
			w.Header().Set("Access-Control-Allow-Headers", "Content-Type")
		}
		if r.Method == http.MethodOptions {
			w.WriteHeader(http.StatusNoContent)
			return
		}
		next.ServeHTTP(w, r)
	})
}

func isLocalOrigin(origin string) bool {
	parsed, err := url.Parse(origin)
	if err != nil || parsed.Scheme == "" || parsed.Host == "" {
		return false
	}
	if parsed.Scheme != "http" && parsed.Scheme != "https" {
		return false
	}
	host := strings.ToLower(parsed.Hostname())
	return host == "localhost" || host == "127.0.0.1" || host == "::1"
}

func methodNotAllowed(w http.ResponseWriter, allowed string) {
	w.Header().Set("Allow", allowed)
	writeJSON(w, http.StatusMethodNotAllowed, map[string]any{"error": "método no permitido"})
}

func writeJSON(w http.ResponseWriter, status int, value any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	encoded, err := json.Marshal(value)
	if err != nil {
		_, _ = fmt.Fprint(w, `{"error":"no se pudo serializar la respuesta"}`)
		return
	}
	_, _ = w.Write(append(encoded, '\n'))
}

// hub mantiene los clientes WebSocket y difunde los pushes del daemon.
type hub struct {
	mu      sync.RWMutex
	clients map[*ws.Conn]struct{}
}

func newHub() *hub {
	return &hub{clients: make(map[*ws.Conn]struct{})}
}

func (h *hub) add(conn *ws.Conn) *ws.Conn {
	h.mu.Lock()
	h.clients[conn] = struct{}{}
	h.mu.Unlock()
	return conn
}

func (h *hub) remove(conn *ws.Conn) {
	h.mu.Lock()
	delete(h.clients, conn)
	h.mu.Unlock()
}

func (h *hub) broadcast(payload []byte) {
	h.mu.RLock()
	targets := make([]*ws.Conn, 0, len(h.clients))
	for conn := range h.clients {
		targets = append(targets, conn)
	}
	h.mu.RUnlock()
	for _, conn := range targets {
		if err := conn.WriteText(payload); err != nil {
			h.remove(conn)
			_ = conn.Close()
		}
	}
}
