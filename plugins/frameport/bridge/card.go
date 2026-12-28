package main

import (
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"path"
	"strings"
	"time"

	"github.com/knallli/alpha2go/ptpip"
)

// Older firmware only exposes PTP object handles while in transfer mode.
// Enter exclusively on a user request. Never issue remote-list or queue reads here.
func (s *session) leaveCard(ctx context.Context) error {
	if !s.inCard {
		return nil
	}
	if err := s.client.SonyDisableContentsTransferMode(ctx); err != nil {
		return fmt.Errorf("恢复拍摄失败，请断开相机后重连（%w）", err)
	}
	s.inCard = false
	s.files = nil
	s.handles = nil
	return nil
}

func (s *session) cardPage(ctx context.Context, reset bool) (result any, err error) {
	c := s.client
	if !s.device.Supports(ptpip.OpSonySetContentsTransferMode) || !s.device.Supports(ptpip.OpGetObjectHandles) {
		return nil, errors.New("此机身不支持无线浏览存储卡")
	}
	if !s.inCard {
		if !reset {
			return nil, errors.New("已退出读卡，请重新打开相机照片")
		}
		if err = c.SonySetContentsTransferMode(ctx); err != nil {
			return nil, fmt.Errorf("无法切换到读卡模式（%w）", err)
		}
		s.inCard = true
		time.Sleep(400 * time.Millisecond)
	}
	defer func() {
		if err != nil {
			err = errors.Join(err, s.leaveCard(ctx))
		}
	}()
	if reset {
		s.files = make(map[string]photo)
		ids, e := c.GetStorageIDs(ctx)
		if e != nil {
			return nil, e
		}
		if len(ids) == 0 || ids[0]&0xffff == 0 {
			return nil, ptpip.ErrSlotEmpty
		}
		s.handles, err = c.GetObjectHandles(ctx, ids[0], 0, ptpip.ParentAll)
		if err != nil {
			return nil, err
		}
		s.index = len(s.handles)
	}
	items := []photo{}
	for n := 0; s.index > 0 && len(items) < 48 && n < 96; n++ {
		s.index--
		handle := s.handles[s.index]
		info, e := c.GetObjectInfo(ctx, handle)
		if e != nil {
			return nil, fmt.Errorf("读取文件信息失败（%w）", e)
		}
		if info.IsFolder() {
			continue
		}
		name := path.Base(strings.ReplaceAll(info.Filename, "\\", "/"))
		if !photoName(name) {
			continue
		}
		t, e := ptpip.ParseDate(info.CaptureDate, time.Local)
		if e != nil {
			t, e = ptpip.ParseDate(info.ModificationDate, time.Local)
		}
		if e != nil {
			t = time.Now()
		}
		id := fmt.Sprintf("ptp-%x-%s-%d", handle, info.CaptureDate, info.CompressedSize)
		p := photo{Parent: info.ParentObject, ID: id, Name: name, Taken: t.Format(dateLayout), Size: uint64(info.CompressedSize), content: handle}
		s.files[id] = p
		items = append(items, p)
	}
	return object{"items": items, "remaining": s.index, "total": len(s.handles)}, nil
}

func photoName(name string) bool {
	switch strings.ToLower(path.Ext(name)) {
	case ".jpg", ".jpeg", ".hif", ".heif", ".heic", ".arw":
		return true
	}
	return false
}

// ILCE-6700 v1.03 prepends a little-endian byte count to both ARW and
// JPEG thumbnails. Other bodies return a bare image.
func thumbnailBytes(b []byte) []byte {
	if len(b) > 4 && uint64(binary.LittleEndian.Uint32(b)) == uint64(len(b)-4) {
		return b[4:]
	}
	return b
}
