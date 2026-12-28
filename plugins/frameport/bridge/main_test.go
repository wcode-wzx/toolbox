package main

import (
	"bytes"
	"fmt"
	"github.com/knallli/alpha2go/ptpip"
	"github.com/knallli/alpha2go/ptpip/ptpiptest"
	"net/netip"
	"os"
	"path/filepath"
	"testing"
)

func TestCameraSession(t *testing.T) {
	ctx := t.Context()
	dir := t.TempDir()
	card := filepath.Join(dir, "slot1", "DCIM", "100MSDCF")
	if err := os.MkdirAll(card, 0700); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"DSC00009.ARW", "DSC00009.JPG", "CLIP.MP4"} {
		if err := os.WriteFile(filepath.Join(card, name), []byte(name), 0600); err != nil {
			t.Fatal(err)
		}
	}
	server, err := ptpiptest.Start(ptpiptest.Options{Dir: dir, A6700: true, Props: []ptpip.SonyProp{
		{Code: ptpip.SonyPropStoreDestination, Type: 4, Enabled: 1, Current: ptpip.SonyValue{Int: ptpip.SonyStoreHostAndCard}},
		{Code: ptpip.SonyPropTransferSize, Type: 4, Enabled: 1, Current: ptpip.SonyValue{Int: ptpip.SonyTransferSmall}},
	}})
	if err != nil {
		t.Fatal(err)
	}
	defer server.Close()
	tunnel, err := ptpiptest.StartSSH("test", "fixture", server.Addr())
	if err != nil {
		t.Fatal(err)
	}
	defer tunnel.Close()
	port := int(netip.MustParseAddrPort(tunnel.Addr()).Port())
	s := &session{}
	defer s.close()
	info, err := s.dial(ctx, request{Host: "127.0.0.1", User: "test", Password: "fixture", Fingerprint: tunnel.Fingerprint}, port)
	if err != nil {
		t.Fatal(err)
	}
	if info.(object)["dual"] != true || info.(object)["small"] != true {
		t.Fatal(info)
	}
	run := func(r request) any {
		t.Helper()
		v, err := s.run(ctx, r)
		if err != nil {
			t.Fatal(err)
		}
		return v
	}
	rows := run(request{Op: "list"}).([]photo)
	if len(rows) != 2 {
		t.Fatalf("unexpected list: %+v", rows)
	}
	path := filepath.Join(dir, ".part")
	if err := os.WriteFile(path, nil, 0600); err != nil {
		t.Fatal(err)
	}
	for _, p := range rows {
		b := run(request{Op: "thumb", ID: p.ID}).([]byte)
		if !bytes.Equal(b, ptpiptest.CompressedData(ptpip.SonyThumbnail)) {
			t.Fatal("thumbnail")
		}
		run(request{Op: "download", ID: p.ID, Target: path})
		got, err := os.ReadFile(path)
		if err != nil || string(got) != p.Name {
			t.Fatal(p, err)
		}
	}
	// The fake Sony responder records delete requests but does not remove files.
	if _, err := s.run(ctx, request{Op: "delete", IDs: []string{rows[0].ID}, Confirmed: true}); err == nil {
		t.Fatal("partial pair allowed")
	}
	if _, err := s.run(ctx, request{Op: "delete", IDs: []string{rows[0].ID, rows[1].ID}}); err == nil {
		t.Fatal("unconfirmed delete allowed")
	}
	if err := s.client.SonyCapture(ctx, false); err != nil {
		t.Fatal(err)
	}
	if run(request{Op: "pending"}) != true {
		t.Fatal("missing capture")
	}
	shot := run(request{Op: "capture", Target: path}).(photo)
	got, err := os.ReadFile(path)
	if err != nil || !bytes.Equal(got, ptpiptest.CapturedImage) || shot.Name != "DSC00001.JPG" {
		t.Fatal(shot, err)
	}
	if run(request{Op: "pending"}) != false {
		t.Fatal("queue not drained")
	}
	if len(server.Deletes()) > 0 || server.Xfer9212.Load() != 0 {
		t.Fatal("unsafe camera operation")
	}
	if _, err := s.run(ctx, request{Op: "delete", IDs: []string{rows[0].ID, rows[1].ID}, Confirmed: true}); err == nil {
		t.Fatal("reported deletion despite files still on simulated card")
	}
	deletes := server.Deletes()
	if len(deletes) != 1 || deletes[0].ContentID != rows[0].content || deletes[0].Slot != 1 {
		t.Fatal("expected one simulated delete for pair", deletes)
	}
}

func TestCardMode(t *testing.T) {
	ctx := t.Context()
	dir := t.TempDir()
	card := filepath.Join(dir, "slot1", "DCIM")
	if err := os.MkdirAll(card, 0700); err != nil {
		t.Fatal(err)
	}
	for n := 0; n < 52; n++ {
		if err := os.WriteFile(filepath.Join(card, fmt.Sprintf("DSC%05d.JPG", n)), []byte("photo"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	server, err := ptpiptest.Start(ptpiptest.Options{Dir: dir, A6700: true, NoRemote: true, Props: []ptpip.SonyProp{
		{Code: ptpip.SonyPropCapturedImages, Type: 4, Enabled: 1, Current: ptpip.SonyValue{Int: 0x8001}},
	}})
	if err != nil {
		t.Fatal(err)
	}
	defer server.Close()
	c, err := ptpip.Dial(ctx, server.Addr(), ptpip.Options{})
	if err != nil {
		t.Fatal(err)
	}
	s := session{client: c, device: &ptpip.DeviceInfo{Operations: []uint16{ptpip.OpGetObjectHandles, ptpip.OpSonySetContentsTransferMode}}}
	defer s.close()
	if err = c.OpenSession(ctx, 1); err != nil {
		t.Fatal(err)
	}
	if _, err = c.SonyHandshake(ctx); err != nil {
		t.Fatal(err)
	}
	run := func(r request) any {
		t.Helper()
		v, e := s.run(ctx, r)
		if e != nil {
			t.Fatal(e)
		}
		return v
	}
	if run(request{Op: "pending"}) != true {
		t.Fatal("legacy queue")
	}
	first := run(request{Op: "list"}).(object)["items"].([]photo)
	if run(request{Op: "health"}) != true || len(first) != 48 || !s.inCard || run(request{Op: "pending"}) != false {
		t.Fatal("expected paused 48-photo page")
	}
	if _, err := s.run(ctx, request{Op: "delete", IDs: []string{first[0].ID}, Confirmed: true}); err == nil || len(server.Deletes()) != 0 {
		t.Fatal("unsupported delete")
	}
	next := run(request{Op: "more"}).(object)["items"].([]photo)
	if len(next) != 4 {
		t.Fatal("missing next page", len(next))
	}
	tmp := filepath.Join(dir, "test.part")
	if err = os.WriteFile(tmp, nil, 0600); err != nil {
		t.Fatal(err)
	}
	run(request{Op: "download", ID: first[0].ID, Target: tmp})
	if b, e := os.ReadFile(tmp); e != nil || string(b) != "photo" {
		t.Fatal(e)
	}
	run(request{Op: "resume"})
	if s.inCard || len(s.files) > 0 || run(request{Op: "pending"}) != true {
		t.Fatal("did not resume shooting")
	}
}

func TestThumbnailPrefix(t *testing.T) {
	jpeg := []byte{0xff, 0xd8, 0xff, 0xe1, 0xff, 0xd9}
	for _, input := range [][]byte{jpeg, append([]byte{6, 0, 0, 0}, jpeg...)} {
		if !bytes.Equal(thumbnailBytes(input), jpeg) {
			t.Fatal("invalid jpeg thumbnail")
		}
	}
	for _, b := range [][]byte{nil, {1, 2, 3}, {2, 0, 0, 0, 5}} {
		if !bytes.Equal(thumbnailBytes(b), b) {
			t.Fatal("unexpected truncation")
		}
	}
}
