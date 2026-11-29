// Package testutil ofrece un daemon TCP falso para las pruebas del gateway.
// Habla exactamente el contrato de juicy-bridge: JSON por línea, respuesta
// {"id","ok","result"|"error"} y push {"event":"state_changed","state":...}
// a los demás clientes tras cada mutación. También permite fijar resultados
// por método (para los métodos nuevos de DB/stems) y emitir pushes arbitrarios
// como `db_changed`.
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

	mu        sync.Mutex
	clients   map[*client]struct{}
	calls     []Call
	responses map[string]json.RawMessage
	errors    map[string]string
	closed    bool
}

// Start arranca un daemon falso en un puerto efímero de 127.0.0.1.
func Start() *Daemon {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	d := &Daemon{
		listener:  listener,
		clients:   make(map[*client]struct{}),
		responses: make(map[string]json.RawMessage),
		errors:    make(map[string]string),
	}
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

// SetResponse fija el resultado devuelto por un método del daemon. result se
// serializa a JSON; útil para simular los métodos nuevos de DB y stems sin
// depender de que el daemon real ya los implemente.
func (d *Daemon) SetResponse(method string, result any) {
	encoded, err := json.Marshal(result)
	if err != nil {
		panic(err)
	}
	d.mu.Lock()
	d.responses[method] = encoded
	d.mu.Unlock()
}

// SetError hace que method responda ok:false con message. Útil para probar la
// propagación de errores del daemon a MCP (isError:true) y al API (502).
func (d *Daemon) SetError(method, message string) {
	d.mu.Lock()
	d.errors[method] = message
	d.mu.Unlock()
}

// errorFor devuelve el error fijado para method, si existe.
func (d *Daemon) errorFor(method string) (string, bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	message, ok := d.errors[method]
	return message, ok
}

// responseFor devuelve el resultado fijado para method, si existe.
func (d *Daemon) responseFor(method string) (json.RawMessage, bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	result, ok := d.responses[method]
	return result, ok
}

// Push envía un evento (por ejemplo `db_changed`) a todas las conexiones
// abiertas, incluida la suscripción persistente del API. fields se añade tal
// cual al objeto del evento junto a su campo `event`.
func (d *Daemon) Push(event string, fields map[string]any) {
	payload := map[string]any{"event": event}
	for key, value := range fields {
		payload[key] = value
	}
	encoded, err := json.Marshal(payload)
	if err != nil {
		panic(err)
	}
	line := append(encoded, '\n')

	d.mu.Lock()
	targets := make([]*client, 0, len(d.clients))
	for c := range d.clients {
		targets = append(targets, c)
	}
	d.mu.Unlock()
	for _, c := range targets {
		writeLine(c, line)
	}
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

		if message, ok := d.errorFor(request.Method); ok {
			failure, _ := json.Marshal(message)
			payload = append([]byte(`{"id":`+string(request.ID)+`,"ok":false,"error":`), failure...)
			payload = append(payload, '}', '\n')
		} else if result, ok := d.responseFor(request.Method); ok {
			payload = append([]byte(`{"id":`+string(request.ID)+`,"ok":true,"result":`), result...)
			payload = append(payload, '}', '\n')
		} else {
			switch request.Method {
			case "fail":
				payload = []byte(`{"id":` + string(request.ID) + `,"ok":false,"error":"fallo simulado"}` + "\n")
			case "badjson":
				payload = []byte("no es json\n")
			case "silent":
				return false
			case "status":
				payload = []byte(`{"id":` + string(request.ID) + `,"ok":true,"result":{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"track":"/assets/audio/demo.wav"},{"id":2,"bpm":124.0,"track":null}]}}` + "\n")
			default:
				result, _ := json.Marshal(map[string]any{
					"method": request.Method,
					"params": request.Params,
				})
				payload = append([]byte(`{"id":`+string(request.ID)+`,"ok":true,"result":`), result...)
				payload = append(payload, '}', '\n')
			}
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
