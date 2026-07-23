import os, subprocess
def run(cmd):
    os.system("echo " + cmd)
    subprocess.check_output(cmd, shell=True)
    password = "s3cr3t"
    api_key = "AKIAIOSFODNN7EXAMPLE"
