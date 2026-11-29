// Package config contiene los flags compartidos por los dos binarios del
// gateway. No hay dependencias externas: solo se usan flags locales.
package config

import (
	"errors"
	"fmt"
	"strconv"
	"strings"
)

const (
	// DefaultBridgeHost es el host del daemon Rust juicy-bridge.
	DefaultBridgeHost = "127.0.0.1"
	// DefaultBridgePort es el puerto TCP del daemon Rust.
	DefaultBridgePort = 8787
	// DefaultAPIPort es el puerto HTTP/WebSocket del gateway.
	DefaultAPIPort = 8080
)

// ErrHelp se devuelve cuando el usuario pidió --help.
var ErrHelp = errors.New("ayuda solicitada")

// Config es la configuración común de juicy-mcp-go y juicy-api.
type Config struct {
	BridgeHost string
	BridgePort int
	APIPort    int
}

// Default devuelve la configuración estándar del producto.
func Default() Config {
	return Config{
		BridgeHost: DefaultBridgeHost,
		BridgePort: DefaultBridgePort,
		APIPort:    DefaultAPIPort,
	}
}

// BridgeAddr devuelve el endpoint TCP del daemon en formato host:puerto.
func (c Config) BridgeAddr() string {
	return netJoinHostPort(c.BridgeHost, c.BridgePort)
}

// APIAddr devuelve el endpoint HTTP local en formato host:puerto.
func (c Config) APIAddr() string {
	return netJoinHostPort("127.0.0.1", c.APIPort)
}

func netJoinHostPort(host string, port int) string {
	return fmt.Sprintf("%s:%d", host, port)
}

// Parse interpreta los flags compartidos. Acepta tanto "--flag valor" como
// "--flag=valor". args no incluye el nombre del binario.
func Parse(args []string) (Config, error) {
	cfg := Default()
	for i := 0; i < len(args); i++ {
		arg := args[i]
		name, inline, hasInline := strings.Cut(arg, "=")
		switch name {
		case "-h", "--help":
			return cfg, ErrHelp
		case "--bridge-host", "--bridge-port", "--api-port":
			value := inline
			if !hasInline {
				if i+1 >= len(args) {
					return cfg, fmt.Errorf("%s requiere un valor", name)
				}
				i++
				value = args[i]
			}
			switch name {
			case "--bridge-host":
				if strings.TrimSpace(value) == "" {
					return cfg, fmt.Errorf("%s no puede estar vacío", name)
				}
				cfg.BridgeHost = value
			case "--bridge-port":
				port, err := parsePort(name, value)
				if err != nil {
					return cfg, err
				}
				cfg.BridgePort = port
			case "--api-port":
				port, err := parsePort(name, value)
				if err != nil {
					return cfg, err
				}
				cfg.APIPort = port
			}
		default:
			return cfg, fmt.Errorf("argumento desconocido: %s", arg)
		}
	}
	return cfg, nil
}

func parsePort(name, value string) (int, error) {
	port, err := strconv.Atoi(value)
	if err != nil || port < 1 || port > 65535 {
		return 0, fmt.Errorf("%s inválido (%s): debe ser un entero entre 1 y 65535", name, value)
	}
	return port, nil
}

// Help devuelve el texto de ayuda de ambos binarios.
func Help(program string) string {
	return fmt.Sprintf(`Uso: %s [opciones]

Opciones compartidas:
  --bridge-host HOST   Host del daemon Rust juicy-bridge (por defecto %s)
  --bridge-port PORT   Puerto TCP del daemon (por defecto %d)
  --api-port PORT      Puerto HTTP local de juicy-api (por defecto %d)
  -h, --help           Muestra esta ayuda

juicy-mcp-go usa --bridge-host y --bridge-port; juicy-api usa además
--api-port. El protocolo MCP es JSON-RPC 2.0 por stdio (una línea por
mensaje). El API escucha solo en 127.0.0.1.`,
		program, DefaultBridgeHost, DefaultBridgePort, DefaultAPIPort)
}
