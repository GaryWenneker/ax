import resource, subprocess, sys, time
t=time.time(); r=subprocess.run(sys.argv[1:], stdin=subprocess.DEVNULL, capture_output=True, text=True); dt=time.time()-t
ru=resource.getrusage(resource.RUSAGE_CHILDREN)
sys.stdout.write(r.stdout[-4000:]); sys.stderr.write(r.stderr[-3000:])
print(f"\n##MEAS exit={r.returncode} wall_s={dt:.2f} maxrss_mb={ru.ru_maxrss/1024:.1f} user_s={ru.ru_utime:.2f} sys_s={ru.ru_stime:.2f}")
