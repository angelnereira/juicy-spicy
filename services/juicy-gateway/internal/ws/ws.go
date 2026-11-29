// Package ws implementa el subconjunto de RFC 6455 que necesita el gateway:
// handshake, envío de frames de texto y recepción de ping/close. No añade
// dependencias externas para que el módulo funcione sin red.
package ws

import (
	"bufio"
	"crypto/sha1"
	"encoding/base64"
	"encoding/binary"
	"fmt"
	"io"
	"net"
	"net/http"
	"strings"
	"sync"
	"time"
)

const guid = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

// maxPayload limita el tamaño de los frames que aceptamos del cliente.
const maxPayload = 1 << 20

// Conn es una conexión WebSocket ya upgrades.
type Conn struct {
	net.Conn
	reader  *bufio.Reader
	writeMu sync.Mutex
}

// Upgrade realiza el handshake HTTP y devuelve la conexión WebSocket.
func Upgrade(w http.ResponseWriter, r *http.Request) (*Conn, error) {
	if !strings.EqualFold(r.Header.Get("Upgrade"), "websocket") ||
		!hasToken(r.Header.Get("Connection"), "upgrade") {
		return nil, fmt.Errorf("se esperaba una petición WebSocket")
	}
	key := r.Header.Get("Sec-WebSocket-Key")
	if len(key) == 0 {
		return nil, fmt.Errorf("falta Sec-WebSocket-Key")
	}
	if r.Header.Get("Sec-WebSocket-Version") != "13" {
		return nil, fmt.Errorf("Sec-WebSocket-Version no soportada")
	}
	decoded, err := base64.StdEncoding.DecodeString(key)
	if err != nil || len(decoded) != 16 {
		return nil, fmt.Errorf("Sec-WebSocket-Key inválida")
	}

	hijacker, ok := w.(http.Hijacker)
	if !ok {
		return nil, fmt.Errorf("el servidor no soporta WebSocket")
	}
	netConn, buffer, err := hijacker.Hijack()
	if err != nil {
		return nil, err
	}

	hash := sha1.Sum([]byte(key + guid))
	accept := base64.StdEncoding.EncodeToString(hash[:])
	_, err = fmt.Fprintf(buffer, "HTTP/1.1 101 Switching Protocols\r\n"+
		"Upgrade: websocket\r\n"+
		"Connection: Upgrade\r\n"+
		"Sec-WebSocket-Accept: %s\r\n\r\n", accept)
	if err != nil {
		netConn.Close()
		return nil, err
	}
	if err := buffer.Flush(); err != nil {
		netConn.Close()
		return nil, err
	}
	return &Conn{Conn: netConn, reader: bufio.NewReader(netConn)}, nil
}

func hasToken(header, token string) bool {
	for _, part := range strings.Split(header, ",") {
		if strings.EqualFold(strings.TrimSpace(part), token) {
			return true
		}
	}
	return false
}

// WriteText envía un frame de texto (sin máscara, como corresponde a un
// servidor). Serializa las escrituras para que varios emisores no entrelacen
// frames.
func (c *Conn) WriteText(payload []byte) error {
	return c.writeFrame(0x1, payload)
}

func (c *Conn) writeFrame(opcode byte, payload []byte) error {
	c.writeMu.Lock()
	defer c.writeMu.Unlock()
	// Un cliente lento no debe bloquear la difusión de pushes a los demás.
	_ = c.Conn.SetWriteDeadline(time.Now().Add(5 * time.Second))

	header := []byte{0x80 | opcode}
	switch {
	case len(payload) < 126:
		header = append(header, byte(len(payload)))
	case len(payload) <= 0xffff:
		header = append(header, 126, 0, 0)
		binary.BigEndian.PutUint16(header[2:], uint16(len(payload)))
	default:
		header = append(header, 127, 0, 0, 0, 0, 0, 0, 0, 0)
		binary.BigEndian.PutUint64(header[2:], uint64(len(payload)))
	}
	if _, err := c.Conn.Write(header); err != nil {
		return err
	}
	if len(payload) > 0 {
		_, err := c.Conn.Write(payload)
		return err
	}
	return nil
}

// ReadLoop atiende frames del cliente hasta que se cierra. Los mensajes de
// texto se ignoran: el canal es solo de salida para pushes del daemon.
func (c *Conn) ReadLoop(onClose func()) {
	defer onClose()
	defer c.Close()
	for {
		opcode, payload, err := c.readFrame()
		if err != nil {
			return
		}
		switch opcode {
		case 0x8: // close
			_ = c.writeFrame(0x8, nil)
			return
		case 0x9: // ping -> pong
			if err := c.writeFrame(0xa, payload); err != nil {
				return
			}
		case 0xa: // pong
		case 0x1: // texto del cliente: no se usa
		default:
			return
		}
	}
}

func (c *Conn) readFrame() (byte, []byte, error) {
	var head [2]byte
	if _, err := io.ReadFull(c.reader, head[:]); err != nil {
		return 0, nil, err
	}
	fin := head[0]&0x80 != 0
	opcode := head[0] & 0x0f
	masked := head[1]&0x80 != 0
	length := uint64(head[1] & 0x7f)

	switch length {
	case 126:
		var ext [2]byte
		if _, err := io.ReadFull(c.reader, ext[:]); err != nil {
			return 0, nil, err
		}
		length = uint64(binary.BigEndian.Uint16(ext[:]))
	case 127:
		var ext [8]byte
		if _, err := io.ReadFull(c.reader, ext[:]); err != nil {
			return 0, nil, err
		}
		length = binary.BigEndian.Uint64(ext[:])
	}
	if length > maxPayload {
		return 0, nil, fmt.Errorf("frame WebSocket demasiado grande")
	}
	if !masked {
		return 0, nil, fmt.Errorf("frame WebSocket del cliente sin máscara")
	}
	if opcode >= 0x8 && (!fin || length > 125) {
		return 0, nil, fmt.Errorf("frame de control WebSocket inválido")
	}

	var mask [4]byte
	if _, err := io.ReadFull(c.reader, mask[:]); err != nil {
		return 0, nil, err
	}
	payload := make([]byte, int(length))
	if _, err := io.ReadFull(c.reader, payload); err != nil {
		return 0, nil, err
	}
	for i := range payload {
		payload[i] ^= mask[i%4]
	}
	if !fin && opcode == 0x1 {
		return 0, nil, fmt.Errorf("mensajes fragmentados no soportados")
	}
	return opcode, payload, nil
}
