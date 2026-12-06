"""RustEDA entrypoint for RustEDA's persistent external-worker protocol."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

from . import worker_control
from .toolchain import digest, read_json, verify, write_json


class FlowError(ValueError):
    def __init__(self, error):
        self.code = error.get("code", "RUSTEDA_FLOW_ERROR")
        super().__init__(error.get("message", json.dumps(error)))


def flow_engine(program, workspace, arguments, require_ok=True):
    command = [program,"flow","--workspace",str(workspace),*arguments]
    r = subprocess.run(command,stdin=subprocess.DEVNULL,capture_output=True,text=True,timeout=180)
    if len(r.stdout)+len(r.stderr)>16*1024**2:
        raise ValueError("RustEDA flow engine response exceeds budget")
    try:
        value=json.loads(r.stdout)
    except ValueError as error:
        raise ValueError("RustEDA flow engine returned no valid JSON: "+r.stderr[-1000:]) from error
    if require_ok and (r.returncode or value.get("ok") is not True):
        raise FlowError(value.get("error") or value)
    return value


def main(argv=None, root=None):
    root=Path(root or Path(__file__).resolve().parents[1])
    p=argparse.ArgumentParser(prog="rusteda flow", description=__doc__)
    p.add_argument("--workspace","-w",type=Path,required=True)
    p.add_argument("--tools",type=Path,default=root/".work/integration/toolchain.json")
    sub=p.add_subparsers(dest="action",required=True)
    init=sub.add_parser("init")
    init.add_argument("--base-rev",required=True)
    selection=init.add_mutually_exclusive_group(required=True)
    selection.add_argument("--design")
    selection.add_argument("--config",type=Path,help="Explicit pinned native IHP flow configuration")
    init.add_argument("--pdk",choices=("sky130","gf180","ihp"))
    run=sub.add_parser("run")
    run.add_argument("--base-rev",required=True)
    run.add_argument("--retry-failed",action="store_true")
    recover=sub.add_parser("recover")
    recover.add_argument("--base-rev",required=True)
    for name in ("report","plan","doctor"):
        q=sub.add_parser(name);q.add_argument("--rev",default="HEAD")
        if name=="report":q.add_argument("--summary-only",action="store_true")
    a=p.parse_args(argv)
    # Recovery must be possible when producer tools, PDK files or manifests changed.
    # The RustEDA flow engine executable still must match the trusted local tool configuration.
    raw_lock=read_json(a.tools)
    lock=verify(raw_lock,recovery=True)
    if "flow_driver" not in lock["programs"]:
        raise ValueError("toolchain predates integrated RustEDA; run ./rusteda tools configure")
    program=lock["programs"]["flow_driver"]["path"]
    workspace=a.workspace.resolve()
    native_ihp=a.action=="init" and (a.config is not None or a.pdk=="ihp")
    if a.action not in ("init","recover"):
        revision=getattr(a,"rev",getattr(a,"base_rev","HEAD"))
        preview=flow_engine(program,workspace,["plan","--rev",revision],require_ok=False)
        native_ihp=preview.get("pdk")=="ihp_sg13g2_ez130"
    if not native_ihp and a.action!="recover":
        verify(raw_lock)
    if a.action=="init":
        if a.base_rev!="empty":
            return dict(ok=False,error=dict(code="REVISION_CONFLICT",message="init requires --base-rev empty"))
        if a.config is not None or a.pdk=="ihp":
            if a.config is not None:
                if a.pdk is not None:raise ValueError("--config contains its PDK; omit --pdk")
                configuration=a.config.resolve()
            else:
                spec=lock.get("ihp_profiles",{}).get(a.design)
                if spec is None:raise ValueError("no pinned IHP profile for this design; use --config")
                configuration=Path(spec["path"])
                if digest(configuration)!=spec["sha256"]:raise ValueError("IHP profile identity changed")
            config=read_json(configuration)
            if config.get("pdk") not in ("ihp_sg13g2_ez130","ihp-sg13g2") or config.get("flow")!="rusteda":
                raise ValueError("--config requires the native IHP/EZ130 worker contract")
            return flow_engine(program,workspace,["init","--base-rev",a.base_rev,"--config",str(configuration)])
        if a.pdk is None:raise ValueError("--design requires --pdk")
        if not re.fullmatch(r"[a-zA-Z0-9_-]{1,128}",a.design):
            raise ValueError("design must be a safe manifest name")
        project=Path(lock["project"]);manifest=project/"fixtures/designs"/(a.design+".json")
        design=read_json(manifest)
        if design.get("name")!=a.design or a.pdk not in design.get("pdks",{}):
            raise ValueError("unknown design/PDK pair")
        canonical_pdk={"sky130":"sky130_fd_sc_hd","gf180":"gf180mcu_fd_sc_mcu7t5v0"}[a.pdk]
        required_legacy = ("python", "rustroad", "gnu_time", "podman")
        missing_legacy = [k for k in required_legacy if k not in lock["programs"]]
        if missing_legacy:
            raise ValueError(
                "legacy containerized sky130/gf180 workspace flow requires "
                + ", ".join(missing_legacy)
                + "; configure them with ./rusteda tools configure --strict-pins "
                "or run the zero-Python native flow via ./rusteda flow run --config design.json --output <dir> --verify native"
            )
        config=dict(schema_version=1,design_name=a.design,pdk=canonical_pdk,flow="rusteda",
                    road=dict(project=str(project),manifest=str(manifest),driver=str(root/"integration/road_worker.py")),
                    tools={k:lock["programs"][k]["path"] for k in required_legacy},
                    limits=dict(timeout_secs=int(design["budgets"]["max_wall_s"]),memory_mib=8192,
                                max_log_bytes=16*1024**2,max_file_bytes=1024**3,max_input_bytes=4*1024**3,
                                max_paths=8,max_state_gib=1,threads=2,max_conflicts=10000))
        identity=hashlib.sha256(json.dumps(config,sort_keys=True).encode()).hexdigest()
        path=root/".work/integration/configs"/(identity+".json")
        if path.exists():
            if read_json(path)!=config:raise ValueError("existing configuration differs")
        else:write_json(path,config)
        return flow_engine(program,workspace,["init","--base-rev",a.base_rev,"--config",str(path)])
    if a.action in ("report","plan","doctor"):
        value=flow_engine(program,workspace,[a.action,"--rev",a.rev],require_ok=False)
        if a.action=="report" and a.summary_only:
            value.pop("inputs",None);value.pop("stages",None)
            if isinstance(value.get("summary"),dict):value["summary"].pop("qualification",None)
        return value
    if a.action=="run":
        worker_control.available()
        with worker_control.scale_lock(root):
            worker_control.require_idle(root)
            args=["prepare","--base-rev",a.base_rev]
            if a.retry_failed:args.append("--retry-failed")
            prepared=flow_engine(program,workspace,args)
            if prepared["status"]=="cached":return prepared
            request_data=worker_control.request(prepared["request"],prepared["request_sha256"])
            worker_control.register(root,request_data,prepared["request"],prepared["request_sha256"])
            receipt=worker_control.execute(prepared["request"],prepared["request_sha256"])
            worker_control.close_registration(root,receipt)
            return flow_engine(program,workspace,["finish","--base-rev",prepared["new_rev"],"--receipt",str(receipt)],require_ok=False)
    worker_control.available()
    active=flow_engine(program,workspace,["worker","--rev",a.base_rev])
    with worker_control.scale_lock(root):
        worker_control.require_idle(root,workspace)
        receipt=worker_control.recover(active["request"],active["request_sha256"])
        worker_control.close_registration(root,receipt)
        return flow_engine(program,workspace,["finish","--base-rev",a.base_rev,"--receipt",str(receipt)],require_ok=False)
