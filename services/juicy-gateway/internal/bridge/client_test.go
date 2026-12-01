package bridge

import (
	"context"
	"encoding/json"
	"net"
	"strings"
	"testing"
	"time"

	"juicy-gateway/internal/testutil"
)

func TestCallSuccess(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()

	client := New(daemon.Host(), daemon.Port())
	result, err := client.Call(context.Background(), "status", nil)
	if err != nil {
		t.Fatal(err)
	}
	var status map[string]any
	if err := json.Unmarshal(result, &status); err != nil {
		t.Fatal(err)
	}
	if status["product"] != "juicy-spicy" {
		t.Fatalf("status inesperado: %s", result)
	}
	calls := daemon.Calls()
	if len(calls) != 1 || calls[0].Method != "status" {
		t.Fatalf("peticiones registradas: %+v", calls)
	}
}

func TestCallForwardsParamsAndReportsDaemonErrors(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	client := New(daemon.Host(), daemon.Port())
	ctx := context.Background()

	if _, err := client.Call(ctx, "hotcue", map[string]any{"deck": 1, "slot": 3}); err != nil {
		t.Fatal(err)
	}
	calls := daemon.Calls()
	if len(calls) != 1 || calls[0].Method != "hotcue" ||
		!strings.Contains(string(calls[0].Params), `"slot":3`) {
		t.Fatalf("parámetros no reenviados: %+v", calls)
	}

	if _, err := client.Call(ctx, "fail", nil); err == nil ||
		!strings.Contains(err.Error(), "fallo simulado") {
		t.Fatalf("error del daemon no propagado: %v", err)
	}
	if _, err := client.Call(ctx, "badjson", nil); err == nil ||
		!strings.Contains(err.Error(), "respuesta inválida") {
		t.Fatalf("respuesta inválida no detectada: %v", err)
	}
	if _, err := client.Call(ctx, "silent", nil); err == nil ||
		!strings.Contains(err.Error(), "sin responder") {
		t.Fatalf("conexión cerrada no detectada: %v", err)
	}
}

func TestUnreachableDaemon(t *testing.T) {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	port := listener.Addr().(*net.TCPAddr).Port
	listener.Close()

	client := New("127.0.0.1", port)
	if _, err := client.Call(context.Background(), "status", nil); err == nil ||
		!strings.Contains(err.Error(), "no responde") {
		t.Fatalf("daemon ausente no detectado: %v", err)
	}
}

func TestListenPushes(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	client := New(daemon.Host(), daemon.Port())
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	received := make(chan json.RawMessage, 1)
	go func() {
		_ = client.ListenPushes(ctx, func(state json.RawMessage) {
			select {
			case received <- state:
			default:
			}
		})
	}()

	// Espera a que la conexión de suscripción esté registrada en el daemon.
	deadline := time.Now().Add(2 * time.Second)
	for daemon.ClientCount() < 1 && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if daemon.ClientCount() < 1 {
		t.Fatal("el pump de pushes no se suscribió al daemon")
	}

	if _, err := client.Call(context.Background(), "set_bpm", map[string]any{"deck": 1, "bpm": 132}); err != nil {
		t.Fatal(err)
	}
	select {
	case state := <-received:
		if !strings.Contains(string(state), "juicy-spicy") {
			t.Fatalf("push inesperado: %s", state)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("no se recibió el push state_changed")
	}
}

func TestAnalysisKeyProjectsFiveFieldsWithoutValidation(t *testing.T) {
	daemon := testutil.Start()
	defer daemon.Close()
	client := New(daemon.Host(), daemon.Port())

	// Valores deliberadamente atípicos: el gateway es un proxy transparente,
	// no valida la longitud ni el rango de waveform.
	daemon.SetResponse("get_analysis", map[string]any{
		"path": "/music/a.wav", "key": "Am", "estimated_bpm": 128.5,
		"energy": 0.75, "waveform": []any{-1, 2.5}, "waveform_source": "analysis",
		"extra": "no se expone",
	})
	raw, err := client.AnalysisKey(context.Background(), "/music/a.wav")
	if err != nil {
		t.Fatal(err)
	}
	var projection map[string]any
	if err := json.Unmarshal(raw, &projection); err != nil {
		t.Fatal(err)
	}
	if len(projection) != 5 || projection["key"] != "Am" ||
		projection["estimated_bpm"] != 128.5 || projection["energy"] != 0.75 ||
		projection["waveform_source"] != "analysis" {
		t.Fatalf("proyección inesperada: %s", raw)
	}
	waveform, ok := projection["waveform"].([]any)
	if !ok || len(waveform) != 2 || waveform[0] != float64(-1) || waveform[1] != float64(2.5) {
		t.Fatalf("waveform no reenviado tal cual: %s", raw)
	}

	// Campos ausentes se normalizan a null, manteniendo la forma estable.
	daemon.SetResponse("get_analysis", map[string]any{"key": "C"})
	raw, err = client.AnalysisKey(context.Background(), "/music/b.mp3")
	if err != nil {
		t.Fatal(err)
	}
	projection = nil
	if err := json.Unmarshal(raw, &projection); err != nil {
		t.Fatal(err)
	}
	if len(projection) != 5 || projection["estimated_bpm"] != nil ||
		projection["energy"] != nil || projection["waveform"] != nil ||
		projection["waveform_source"] != nil {
		t.Fatalf("proyección con campos ausentes inesperada: %s", raw)
	}
}
