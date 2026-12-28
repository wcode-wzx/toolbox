package main

import (
	"context"
	"errors"
	"fmt"
	"github.com/knallli/alpha2go/ptpip"
)

func (s *session) canDelete() bool {
	return s.device != nil && s.device.SupportsSonyRemoteTransfer() && s.device.Supports(ptpip.OpSonyDeleteContent)
}

// Sony deletes a content, potentially containing both a RAW and a JPEG.
// Never widen the selection to include files missing from the confirmation.
func (s *session) deleteSelected(ctx context.Context, r request) (any, error) {
	if !s.canDelete() || s.inCard {
		return nil, errors.New("这台相机当前不支持无线删除")
	}
	if !r.Confirmed || len(r.IDs) == 0 {
		return nil, errors.New("未确认删除")
	}
	chosen := map[string]bool{}
	groups := map[uint32]bool{}
	for _, id := range r.IDs {
		p, ok := s.files[id]
		if !ok || p.content == 0 || chosen[id] {
			return nil, errors.New("选择已失效，请刷新")
		}
		chosen[id] = true
		groups[p.content] = true
	}
	rows, err := s.client.SonyListAllContents(ctx, slot)
	if err != nil {
		return nil, err
	}
	checked := map[uint32]bool{}
	for _, ct := range rows {
		if !groups[ct.ID] {
			continue
		}
		files := listed([]ptpip.SonyContent{ct})
		if checked[ct.ID] || ct.Protected || ct.Dummy || len(files) == 0 || len(files) != len(ct.Files) {
			return nil, errors.New("包含受保护照片或其他关联文件，已取消删除")
		}
		for _, p := range files {
			if !chosen[p.ID] || s.files[p.ID] != p {
				return nil, errors.New("内容已变化或未选中全部关联照片，已取消删除")
			}
			delete(chosen, p.ID)
		}
		checked[ct.ID] = true
	}
	if len(chosen) > 0 || len(checked) != len(groups) {
		return nil, errors.New("相机文件已变化，请刷新")
	}
	// Invalidate handles before sending the first irreversible operation.
	s.files = nil
	n := 0
	for id := range checked {
		if err := s.client.SonyDeleteContent(ctx, slot, id); err != nil {
			return nil, fmt.Errorf("已提交 %d 组，后续删除失败，请核对存储卡（%w）", n, err)
		}
		n++
	}
	after, err := s.client.SonyListAllContents(ctx, slot)
	if err != nil {
		return nil, fmt.Errorf("已发出删除请求，无法核实结果（%w）", err)
	}
	for _, ct := range after {
		if checked[ct.ID] {
			return nil, errors.New("相机仍列出部分所选文件，请刷新确认")
		}
	}
	return len(r.IDs), nil
}
