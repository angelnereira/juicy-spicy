// Package testutil ofrece un daemon TCP falso para las pruebas del gateway.
// Habla exactamente el contrato de juicy-bridge: JSON por línea, respuesta
// {"id","ok","result"|"error"} y push {"event":"state_changed","state":...}
// a los demás clientes tras cada mutación.
package testutil

import (
	"bufio"
	"encoding/json"
	"net"
	"strconv"
	"sync"
)

// Call es una petición registrada por el daemon falso.
type Call struct {
	Method string
	Params json.RawMessage
}

type client struct {
	conn    net.Conn
	writeMu sync.Mutex
}

// Daemon es un servidor TCP efímero sin red externa.
type Daemon struct {
	listener net.Listener

	mu      sync.Mutex
	clients map[*client]struct{}
	calls   []Call
	closed  bool
}

// Start arranca un daemon falso en un puerto efímero de 127.0.0.1.
func Start() *Daemon {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	d := &Daemon{listener: listener, clients: make(map[*client]struct{})}
	go d.accept()
	return d
}

// Host devuelve el host al que conectarse.
func (d *Daemon) Host() string { return "127.0.0.1" }

// Port devuelve el puerto efímero del daemon falso.
func (d *Daemon) Port() int {
	return d.listener.Addr().(*net.TCPAddr).Port
}

// Addr devuelve host:puerto del daemon falso.
func (d *Daemon) Addr() string {
	return net.JoinHostPort(d.Host(), strconv.Itoa(d.Port()))
}

// Calls devuelve una copia de las peticiones recibidas.
func (d *Daemon) Calls() []Call {
	d.mu.Lock()
	defer d.mu.Unlock()
	return append([]Call(nil), d.calls...)
}

// ClientCount devuelve el número de conexiones abiertas (útil para esperar a
// que el pump de pushes del API esté suscrito).
func (d *Daemon) ClientCount() int {
	d.mu.Lock()
	defer d.mu.Unlock()
	return len(d.clients)
}

// Close cierra el listener y todas las conexiones activas.
func (d *Daemon) Close() {
	d.mu.Lock()
	d.closed = true
	for c := range d.clients {
		_ = c.conn.Close()
	}
	d.clients = make(map[*client]struct{})
	d.mu.Unlock()
	_ = d.listener.Close()
}

func (d *Daemon) accept() {
	for {
		conn, err := d.listener.Accept()
		if err != nil {
			return
		}
		c := &client{conn: conn}
		d.mu.Lock()
		if d.closed {
			d.mu.Unlock()
			conn.Close()
			return
		}
		d.clients[c] = struct{}{}
		d.mu.Unlock()
		go d.handle(c)
	}
}

func (d *Daemon) handle(c *client) {
	defer func() {
		d.mu.Lock()
		delete(d.clients, c)
		d.mu.Unlock()
		c.conn.Close()
	}()
	reader := bufio.NewReader(c.conn)
	for {
		line, err := reader.ReadBytes('\n')
		if len(line) > 0 && !d.respond(c, line) {
			return
		}
		if err != nil {
			return
		}
	}
}

// respond devuelve false cuando la conexión debe cerrarse sin responder.
func (d *Daemon) respond(c *client, line []byte) bool {
	var request struct {
		ID     json.RawMessage `json:"id"`
		Method string          `json:"method"`
		Params json.RawMessage `json:"params"`
	}
	var payload []byte
	if err := json.Unmarshal(line, &request); err != nil {
		payload = []byte(`{"id":null,"ok":false,"error":"JSON inválido"}` + "\n")
	} else {
		d.mu.Lock()
		d.calls = append(d.calls, Call{Method: request.Method, Params: request.Params})
		d.mu.Unlock()

		switch request.Method {
		case "fail":
			payload = []byte(`{"id":` + string(request.ID) + `,"ok":false,"error":"fallo simulado"}` + "\n")
		case "badjson":
			payload = []byte("no es json\n")
		case "silent":
			return false
		case "status":
			payload = []byte(`{"id":` + string(request.ID) + `,"ok":true,"result":{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0},{"id":2,"bpm":124.0}]}}` + "\n")
		default:
			result, _ := json.Marshal(map[string]any{
				"method": request.Method,
				"params": request.Params,
			})
			payload = append([]byte(`{"id":`+string(request.ID)+`,"ok":true,"result":`), result...)
			payload = append(payload, '}', '\n')
		}
	}
	if !writeLine(c, payload) {
		return false
	}
	if request.Method != "status" && request.Method != "fail" && request.Method != "badjson" {
		d.broadcast(c, []byte(`{"event":"state_changed","state":{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0}]}}`+"\n"))
	}
	return true
}

func (d *Daemon) broadcast(origin *client, line []byte) {
	d.mu.Lock()
	targets := make([]*client, 0, len(d.clients))
	for c := range d.clients {
		if c != origin {
			targets = append(targets, c)
		}
	}
	d.mu.Unlock()
	for _, c := range targets {
		writeLine(c, line)
	}
}

func writeLine(c *client, payload []byte) bool {
	c.writeMu.Lock()
	defer c.writeMu.Unlock()
	_, err := c.conn.Write(payload)
	return err == nil
}
