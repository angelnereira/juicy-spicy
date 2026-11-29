// Package api expone el daemon Rust como HTTP local y WebSocket.
//
// Endpoints:
//
//	GET  /health          estado del proceso (no consulta al daemon)
//	GET  /status          snapshot del daemon
//	POST /command         {"method":"...","params":{...}} reenviado al daemon
//	GET  /ws              proxy de los eventos state_changed del daemon
//
// CORS se permite solo a orígenes localhost. Nunca se registran parámetros,
// tokens ni secretos en los logs.
package api

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"net/url"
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
	mux.HandleFunc("/ws", s.websocket)
	return localOnlyCORS(mux)
}

// StartPushPump mantiene una conexión de suscripción al daemon y reparte cada
// state_changed a los clientes WebSocket conectados. Se reconecta ante cortes.
func (s *Server) StartPushPump(ctx context.Context) {
	for ctx.Err() == nil {
		err := s.bridge.ListenPushes(ctx, func(state json.RawMessage) {
			payload, marshalErr := json.Marshal(map[string]any{
				"event": "state_changed",
				"state": state,
			})
			if marshalErr == nil {
				s.hub.broadcast(payload)
			}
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
