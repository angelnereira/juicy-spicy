package config

import (
	"errors"
	"testing"
)

func TestDefaults(t *testing.T) {
	cfg, err := Parse(nil)
	if err != nil {
		t.Fatal(err)
	}
	if cfg.BridgeAddr() != "127.0.0.1:8787" || cfg.APIAddr() != "127.0.0.1:8080" {
		t.Fatalf("direcciones por defecto inesperadas: %+v", cfg)
	}
}

func TestParsesSharedFlags(t *testing.T) {
	cfg, err := Parse([]string{
		"--bridge-host", "localhost",
		"--bridge-port", "9000",
		"--api-port=9090",
	})
	if err != nil {
		t.Fatal(err)
	}
	if cfg.BridgeAddr() != "localhost:9000" || cfg.APIAddr() != "127.0.0.1:9090" {
		t.Fatalf("flags mal interpretados: %+v", cfg)
	}
}

func TestHelpAndErrors(t *testing.T) {
	_, err := Parse([]string{"--help"})
	if !errors.Is(err, ErrHelp) {
		t.Fatalf("--help devolvió %v", err)
	}
	for _, args := range [][]string{
		{"--bridge-port", "abc"},
		{"--bridge-port", "70000"},
		{"--api-port", "0"},
		{"--bridge-host"},
		{"--desconocido"},
	} {
		if _, err := Parse(args); err == nil {
			t.Fatalf("%v debería fallar", args)
		}
	}
	if Help("juicy-api") == "" {
		t.Fatal("la ayuda no puede estar vacía")
	}
}
