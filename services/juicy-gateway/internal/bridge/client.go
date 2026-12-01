// Package bridge implementa el cliente del protocolo TCP de juicy-bridge.
//
// Contrato del daemon (no cambia): una línea JSON por mensaje.
//
//	petición: {"id":"1","method":"status","params":{}}
//	éxito:    {"id":"1","ok":true,"result":<valor>}
//	error:    {"id":"1","ok":false,"error":"..."}
//	push:     {"event":"state_changed","state":<snapshot>}
//	push:     {"event":"db_changed", ...}
//	push:     {"event":"vu_changed", ...}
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

// DeckTrackPath consulta el snapshot y devuelve la ruta de la pista cargada
// en un deck. Es best-effort: cualquier fallo devuelve "". Permite que las
// tools públicas denominadas por deck (stems) lleguen al daemon, que identifica
// los stems por pista (`path`/`track_id`).
func (c *Client) DeckTrackPath(ctx context.Context, deck int) string {
	raw, err := c.Call(ctx, "status", nil)
	if err != nil {
		return ""
	}
	var snapshot struct {
		Decks []struct {
			ID    int    `json:"id"`
			Track string `json:"track"`
		} `json:"decks"`
	}
	if json.Unmarshal(raw, &snapshot) != nil {
		return ""
	}
	for _, item := range snapshot.Decks {
		if item.ID == deck {
			return item.Track
		}
	}
	return ""
}

// AnalysisKey reenvía get_analysis {path} y devuelve solo el subconjunto
// público {key, estimated_bpm, energy, waveform, waveform_source}. Los campos
// que el daemon no incluya se devuelven como null para que la forma de la
// respuesta sea estable. Es un proxy transparente: no valida la longitud ni
// los valores de waveform.
func (c *Client) AnalysisKey(ctx context.Context, path string) (json.RawMessage, error) {
	raw, err := c.Call(ctx, "get_analysis", map[string]any{"path": path})
	if err != nil {
		return nil, err
	}
	var decoded map[string]json.RawMessage
	if err := json.Unmarshal(raw, &decoded); err != nil {
		return nil, fmt.Errorf("get_analysis devolvió un resultado inválido: %w", err)
	}
	if decoded == nil {
		return nil, fmt.Errorf("get_analysis devolvió un resultado inválido: null")
	}
	projection := make(map[string]json.RawMessage, 5)
	for _, field := range []string{"key", "estimated_bpm", "energy", "waveform", "waveform_source"} {
		value := json.RawMessage("null")
		if found, ok := decoded[field]; ok && len(found) > 0 {
			value = found
		}
		projection[field] = value
	}
	return json.Marshal(projection)
}

// SearchLibrary reenvía db_query con filters {search:query, folder_path} y
// normaliza la respuesta a {tracks, count}. Limit se envía como parámetro
// superior solo cuando es positivo; 0 significa "sin límite".
func (c *Client) SearchLibrary(ctx context.Context, query, folderPath string, limit int) (json.RawMessage, error) {
	filters := map[string]any{"search": query}
	if folderPath != "" {
		filters["folder_path"] = folderPath
	}
	params := map[string]any{"filters": filters}
	if limit > 0 {
		params["limit"] = limit
	}
	raw, err := c.Call(ctx, "db_query", params)
	if err != nil {
		return nil, err
	}
	return projectTracks(raw)
}

// projectTracks acepta tanto una lista de pistas como un objeto con `tracks`;
// en ambos casos expone {tracks, count} con el tipo de `tracks` estable.
func projectTracks(raw json.RawMessage) (json.RawMessage, error) {
	tracks := json.RawMessage("[]")
	count := 0

	var array []json.RawMessage
	if json.Unmarshal(raw, &array) == nil && array != nil {
		tracks, count = raw, len(array)
	} else {
		var object map[string]json.RawMessage
		if json.Unmarshal(raw, &object) != nil || object == nil {
			return nil, fmt.Errorf("db_query devolvió un resultado inválido")
		}
		if found, ok := object["tracks"]; ok && len(found) > 0 && string(found) != "null" {
			tracks = found
		}
		if found, ok := object["count"]; ok {
			var number float64
			if json.Unmarshal(found, &number) == nil && number >= 0 {
				count = int(number)
			}
		}
		if count == 0 {
			var found []json.RawMessage
			if json.Unmarshal(tracks, &found) == nil {
				count = len(found)
			}
		}
	}
	return json.Marshal(struct {
		Tracks json.RawMessage `json:"tracks"`
		Count  int             `json:"count"`
	}{Tracks: tracks, Count: count})
}

// DeckVU lee el snapshot del daemon y devuelve {deck, vu:[f32;2]}. Acepta la
// pareja estéreo dentro del deck (`decks[i].vu`), un `vu` raíz con dos medidas
// o un `vu` raíz indexado por deck. Si el snapshot no trae VU, devuelve error.
func (c *Client) DeckVU(ctx context.Context, deck int) (json.RawMessage, error) {
	raw, err := c.Call(ctx, "status", nil)
	if err != nil {
		return nil, err
	}
	vu, ok := vuFromSnapshot(raw, deck)
	if !ok {
		return nil, fmt.Errorf("el status del daemon no incluye vu para el deck %d", deck)
	}
	return json.Marshal(struct {
		Deck int        `json:"deck"`
		VU   [2]float32 `json:"vu"`
	}{Deck: deck, VU: vu})
}

func vuFromSnapshot(raw json.RawMessage, deck int) ([2]float32, bool) {
	var snapshot struct {
		VU    any `json:"vu"`
		Decks []struct {
			ID int `json:"id"`
			VU any `json:"vu"`
		} `json:"decks"`
	}
	if json.Unmarshal(raw, &snapshot) != nil {
		return [2]float32{}, false
	}
	for _, item := range snapshot.Decks {
		if item.ID == deck {
			if vu, ok := parseVU(item.VU); ok {
				return vu, true
			}
		}
	}
	if vu, ok := parseVU(snapshot.VU); ok {
		return vu, true
	}
	if pairs, ok := snapshot.VU.([]any); ok && deck >= 1 && deck <= len(pairs) {
		if vu, ok := parseVU(pairs[deck-1]); ok {
			return vu, true
		}
	}
	return [2]float32{}, false
}

func parseVU(value any) ([2]float32, bool) {
	items, ok := value.([]any)
	if !ok || len(items) != 2 {
		return [2]float32{}, false
	}
	var vu [2]float32
	for i, item := range items {
		number, ok := item.(float64)
		if !ok {
			return [2]float32{}, false
		}
		vu[i] = float32(number)
	}
	return vu, true
}

func (c *Client) dial(ctx context.Context) (net.Conn, error) {
	dialer := net.Dialer{Timeout: c.timeout}
	conn, err := dialer.DialContext(ctx, "tcp", c.addr)
	if err != nil {
		return nil, fmt.Errorf("daemon juicy-bridge no responde en %s: %w", c.addr, err)
	}
	return conn, nil
}

// ListenEvents mantiene una conexión abierta y entrega los pushes del daemon.
// Se aceptan `state_changed`, `db_changed` y `vu_changed`; raw es el objeto JSON
// completo del evento, listo para reenviarlo al WebSocket sin reconstruirlo.
// Devuelve el error de transporte al cerrarse; el llamador puede reconectar.
func (c *Client) ListenEvents(ctx context.Context, onEvent func(name string, raw json.RawMessage)) error {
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
			var envelope struct {
				Event string `json:"event"`
			}
			if json.Unmarshal(line, &envelope) == nil {
				switch envelope.Event {
				case "state_changed", "db_changed", "vu_changed":
					onEvent(envelope.Event, json.RawMessage(line))
				}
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

// ListenPushes conserva la interfaz original: entrega solo el campo `state`
// de los eventos `state_changed`. Es un envoltorio de ListenEvents.
func (c *Client) ListenPushes(ctx context.Context, onState func(state json.RawMessage)) error {
	return c.ListenEvents(ctx, func(name string, raw json.RawMessage) {
		if name != "state_changed" {
			return
		}
		var event struct {
			State json.RawMessage `json:"state"`
		}
		if json.Unmarshal(raw, &event) == nil && len(event.State) > 0 {
			onState(event.State)
		}
	})
}
