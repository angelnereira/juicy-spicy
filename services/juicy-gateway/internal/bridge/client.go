// Package bridge implementa el cliente del protocolo TCP de juicy-bridge.
//
// Contrato del daemon (no cambia): una línea JSON por mensaje.
//
//	petición: {"id":"1","method":"status","params":{}}
//	éxito:    {"id":"1","ok":true,"result":<valor>}
//	error:    {"id":"1","ok":false,"error":"..."}
//	push:     {"event":"state_changed","state":<snapshot>}
//
// Cada llamada abre su propia conexión con un timeout corto, igual que el
// servidor MCP de Rust. El push se lee en una conexión distinta y permanente
// (ListenPushes) para que el daemon no excluya al originante del evento.
package bridge

import (
	"bufio"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"strconv"
	"sync/atomic"
	"time"
)

// DefaultTimeout es el plazo de conexión y de respuesta al daemon.
const DefaultTimeout = 2 * time.Second

// Client envía comandos al daemon por TCP, una conexión por petición.
type Client struct {
	addr    string
	timeout time.Duration
	nextID  atomic.Uint64
}

// New crea un cliente para host:puerto.
func New(host string, port int) *Client {
	return &Client{
		addr:    net.JoinHostPort(host, strconv.Itoa(port)),
		timeout: DefaultTimeout,
	}
}

// Addr devuelve el endpoint al que se conecta el cliente.
func (c *Client) Addr() string { return c.addr }

type response struct {
	ID     json.RawMessage `json:"id"`
	OK     bool            `json:"ok"`
	Result json.RawMessage `json:"result"`
	Error  string          `json:"error"`
}

// Call envía un método con sus parámetros y devuelve el campo result sin
// interpretar. Los errores de transporte y los errores del daemon se
// distinguen en el mensaje para que el MCP pueda mostrar `isError: true`.
func (c *Client) Call(ctx context.Context, method string, params any) (json.RawMessage, error) {
	if params == nil {
		params = json.RawMessage("{}")
	}
	payload, err := json.Marshal(struct {
		ID     string `json:"id"`
		Method string `json:"method"`
		Params any    `json:"params"`
	}{
		ID:     strconv.FormatUint(c.nextID.Add(1), 10),
		Method: method,
		Params: params,
	})
	if err != nil {
		return nil, fmt.Errorf("no se pudo serializar la petición al daemon: %w", err)
	}

	conn, err := c.dial(ctx)
	if err != nil {
		return nil, err
	}
	defer conn.Close()

	line := append(payload, '\n')
	deadline := time.Now().Add(c.timeout)
	if err := conn.SetDeadline(deadline); err != nil {
		return nil, fmt.Errorf("daemon juicy-bridge no responde en %s: %w", c.addr, err)
	}
	if _, err := conn.Write(line); err != nil {
		return nil, fmt.Errorf("daemon juicy-bridge no responde en %s: %w", c.addr, err)
	}

	raw, err := bufio.NewReader(conn).ReadBytes('\n')
	if len(raw) == 0 {
		if err == io.EOF {
			return nil, fmt.Errorf("daemon juicy-bridge cerró la conexión sin responder (%s)", c.addr)
		}
		return nil, fmt.Errorf("daemon juicy-bridge no responde en %s: %w", c.addr, err)
	}

	var decoded response
	if err := json.Unmarshal(raw, &decoded); err != nil {
		return nil, fmt.Errorf("respuesta inválida del daemon (%s): %w", c.addr, err)
	}
	if !decoded.OK {
		message := decoded.Error
		if message == "" {
			message = "respuesta inválida del daemon"
		}
		return nil, fmt.Errorf("juicy-bridge (%s): %s", c.addr, message)
	}
	if len(decoded.Result) == 0 {
		return json.RawMessage("null"), nil
	}
	return decoded.Result, nil
}

func (c *Client) dial(ctx context.Context) (net.Conn, error) {
	dialer := net.Dialer{Timeout: c.timeout}
	conn, err := dialer.DialContext(ctx, "tcp", c.addr)
	if err != nil {
		return nil, fmt.Errorf("daemon juicy-bridge no responde en %s: %w", c.addr, err)
	}
	return conn, nil
}

// ListenPushes mantiene una conexión abierta y entrega los eventos
// `state_changed` del daemon como el snapshot ya serializado. Devuelve el
// error de transporte al cerrarse; el llamador puede reconectar.
func (c *Client) ListenPushes(ctx context.Context, onState func(state json.RawMessage)) error {
	conn, err := c.dial(ctx)
	if err != nil {
		return err
	}
	defer conn.Close()

	// El hilo que cancela el contexto también debe despertar la lectura.
	done := make(chan struct{})
	go func() {
		select {
		case <-ctx.Done():
			conn.SetReadDeadline(time.Now())
		case <-done:
		}
	}()
	defer close(done)

	reader := bufio.NewReader(conn)
	for {
		line, err := reader.ReadBytes('\n')
		if len(line) > 0 {
			var event struct {
				Event string          `json:"event"`
				State json.RawMessage `json:"state"`
			}
			if json.Unmarshal(line, &event) == nil && event.Event == "state_changed" && len(event.State) > 0 {
				onState(event.State)
			}
		}
		if err != nil {
			if ctx.Err() != nil {
				return ctx.Err()
			}
			return fmt.Errorf("push de juicy-bridge no disponible en %s: %w", c.addr, err)
		}
	}
}
